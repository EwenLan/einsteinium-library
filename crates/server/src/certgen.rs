//! 运行期 TLS 证书：缺失时自动生成，访问地址变化时用原 CA 重签。
//!
//! 设计要点：
//! - 只用 P-256（rcgen + ring）：ring 已验证在生产使用，不引入原生构建依赖。
//! - CA 一旦生成就复用（手机只需信任一次）；只有访问地址变化时才重签**服务器证书**。
//! - `[tls].auto_generate = false` 时完全不碰证书：不探测 IP、不生成、不重签。
//! - 已存在的证书文件优先于生成逻辑：运维用外部 CA 预置的证书不会被覆盖
//!   （除非 `regenerate_on_ip_change = true` 且 SAN 缺当前地址，此时用该 CA 重签叶证书）。
//! - 生成失败不 panic：记录警告并降级为 HTTP（与原有行为一致）。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

use anyhow::Context;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyIdMethod, KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, SanType,
};
use x509_parser::prelude::{FromDer, GeneralName, X509Certificate};

use crate::config::Config;

const SERVER_CERT_DAYS: i64 = 825;
const CA_CERT_DAYS: i64 = 3650;
const SERVER_CN: &str = "einsteinium-library";
const CA_CN: &str = "Einsteinium Library CA";

/// 显式指定 P-256 / SHA-256：rcgen 在 ring 后端下默认会选 P-384，
/// 这里固定曲线，保证证书体积、握手开销与 iOS/Android 兼容性都按 P-256 走。
fn generate_key() -> anyhow::Result<KeyPair> {
    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .context("生成 P-256 私钥失败（rcgen/ring 初始化异常）")
}

/// 启动期 TLS 准备结果。
pub struct TlsOutcome {
    /// 最终是否启用 HTTPS（配置要求 + 证书可用）。
    pub https_enabled: bool,
    /// 主地址（二维码 / `/api/v1/health` 的 lan_url）：`public_host`，否则按 `address_family` 选族。
    pub host: String,
    /// 另一族的地址（仅终端展示；例如主地址是 IPv6 时这里是 IPv4）。
    pub secondary_host: Option<String>,
    /// 本次是否写入了证书文件。
    pub generated: bool,
    /// 本次是否新建了 CA（手机需要重新安装描述文件）。
    pub new_ca: bool,
    /// 给运维看的补充说明（写日志用）。
    pub note: Option<String>,
}

/// 准备 TLS：解析访问地址，必要时生成 / 重签证书。
pub fn prepare(config: &Config) -> anyhow::Result<TlsOutcome> {
    let family = crate::net::AddressFamily::parse(&config.server.address_family)?;
    let hosts = resolve_hosts(&config.server.public_host, family);
    let host = hosts.primary.clone();
    let secondary_host = hosts.secondary.clone();

    if !config.tls.auto_generate {
        let cert_path = PathBuf::from(&config.server.cert_path);
        let key_path = PathBuf::from(&config.server.key_path);
        let present = cert_path.is_file() && key_path.is_file();
        // auto_generate=false 时不做任何探测/生成，只用文件是否存在决定是否开 HTTPS。
        return Ok(TlsOutcome {
            https_enabled: config.server.enable_https && present,
            host,
            secondary_host: secondary_host.clone(),
            generated: false,
            new_ca: false,
            note: if config.server.enable_https && !present {
                Some(format!(
                    "auto_generate=false 且证书不存在：{} / {}",
                    cert_path.display(),
                    key_path.display()
                ))
            } else {
                None
            },
        });
    }

    if !config.server.enable_https {
        return Ok(TlsOutcome {
            https_enabled: false,
            host,
            secondary_host,
            generated: false,
            new_ca: false,
            note: Some("enable_https=false，跳过证书准备".to_string()),
        });
    }

    let material = match ensure_material(config, &hosts) {
        Ok(material) => material,
        Err(error) => {
            // 生成失败时不能让整个服务起不来：已有证书就继续用，没有就退化为 HTTP。
            let cert_path = PathBuf::from(&config.server.cert_path);
            let key_path = PathBuf::from(&config.server.key_path);
            let existing = cert_path.is_file() && key_path.is_file();
            tracing::warn!(%error, "自动准备 TLS 证书失败");
            return Ok(TlsOutcome {
                https_enabled: existing,
                host,
                secondary_host,
                generated: false,
                new_ca: false,
                note: Some(format!("自动准备证书失败：{error}")),
            });
        }
    };

    Ok(TlsOutcome {
        https_enabled: true,
        host,
        secondary_host,
        generated: material.generated,
        new_ca: material.new_ca,
        note: material.note,
    })
}

/// 解析对外地址：`public_host` 优先；为空时按 `address_family` 选主地址，
/// 另一族的地址作为次地址（终端里两个 URL 都打印）。
fn resolve_hosts(public_host: &str, family: crate::net::AddressFamily) -> ResolvedHosts {
    let normalised = normalise_public_host(public_host);
    if !normalised.is_empty() {
        // 显式指定就只认它，不再自动补本机其他地址。
        let sans = match normalised.parse::<IpAddr>() {
            Ok(address) => vec![format!("ip:{address}")],
            Err(_) => vec![format!("dns:{}", normalised.to_ascii_lowercase())],
        };
        return ResolvedHosts {
            primary: normalised,
            secondary: None,
            sans,
        };
    }

    let local = crate::net::detect_local();
    let (primary_address, secondary_address) = crate::net::pick_primary(local, family);
    let mut sans = vec![format!("ip:{primary_address}")];
    if let Some(address) = secondary_address {
        sans.push(format!("ip:{address}"));
    }
    ResolvedHosts {
        primary: crate::net::format_host(primary_address),
        secondary: secondary_address.map(crate::net::format_host),
        sans,
    }
}

/// 地址解析结果：主地址（二维码 / HTTPS URL）、次地址（另一族，仅展示）、本机 IP 列表（放进证书 SAN）。
struct ResolvedHosts {
    primary: String,
    secondary: Option<String>,
    sans: Vec<String>,
}

/// 容错处理常见写法：`https://host:8443/` → `host`。
fn normalise_public_host(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host_part = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    // 去掉端口；IPv6 字面量 `[::1]:8443` 保留方括号内的内容。
    if host_part.starts_with('[')
        && let Some(end) = host_part.find(']')
    {
        return host_part[..=end].to_string();
    }
    match host_part.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) => host.to_string(),
        _ => host_part.to_string(),
    }
}

struct Material {
    generated: bool,
    new_ca: bool,
    note: Option<String>,
}

fn ensure_material(config: &Config, hosts: &ResolvedHosts) -> anyhow::Result<Material> {
    let cert_path = PathBuf::from(&config.server.cert_path);
    let key_path = PathBuf::from(&config.server.key_path);
    let ca_path = PathBuf::from(&config.server.ca_path);
    let ca_key_path = PathBuf::from(&config.server.ca_key_path);
    let mobileconfig_path = PathBuf::from(&config.server.ca_mobileconfig_path);

    if let Some(parent) = cert_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建证书目录 {} 失败", parent.display()))?;
    }

    let wanted = desired_names(hosts);
    let mut note = None;
    let mut generated = false;
    let mut new_ca = false;

    // ---- CA ----
    let ca_key_pem = std::fs::read_to_string(&ca_key_path).ok();
    let ca_cert_pem = std::fs::read_to_string(&ca_path).ok();
    let (issuer, ca_der) = match (ca_key_pem, ca_cert_pem) {
        (Some(key_pem), Some(cert_pem)) => {
            let key = KeyPair::from_pem(&key_pem).with_context(|| {
                format!(
                    "读取 CA 私钥失败（{}）：自动生成只支持 P-256，若这是旧版脚本生成的 RSA CA，\
                     请删除 certs/ 让程序重新生成，或把 [tls].auto_generate 设为 false 自行管理证书",
                    ca_key_path.display()
                )
            })?;
            let issuer = Issuer::from_ca_cert_pem(&cert_pem, key)
                .context("解析 CA 证书失败（文件可能损坏）")?;
            (
                issuer,
                pem_to_der(&cert_pem).context("CA 证书不是合法的 PEM")?,
            )
        }
        _ => {
            new_ca = true;
            generated = true;
            let (key_pem, cert_pem, der) = generate_ca()?;
            write_pem(&ca_path, &cert_pem, false)?;
            write_pem(&ca_key_path, &key_pem, true)?;
            note = Some("已生成新的本地 CA（手机需安装并信任一次）".to_string());
            let key = KeyPair::from_pem(&key_pem)?;
            let issuer =
                Issuer::from_ca_cert_pem(&cert_pem, key).context("重新解析刚生成的 CA 失败")?;
            (issuer, der)
        }
    };

    // ---- 服务器证书 ----
    let needs_leaf = match (cert_path.is_file(), key_path.is_file()) {
        (true, true) => leaf_needs_reissue(&cert_path, &wanted, config.tls.regenerate_on_ip_change),
        _ => true,
    };

    if needs_leaf {
        let (key_pem, cert_pem) = generate_leaf(&issuer, hosts)?;
        write_pem(&key_path, &key_pem, true)?;
        write_pem(&cert_path, &cert_pem, false)?;
        generated = true;
        if note.is_none() {
            note = Some(format!("已按当前访问地址 {} 生成服务器证书", hosts.primary));
        }
    }

    // ---- iOS 描述文件（只在缺失时写，避免每次启动都改文件） ----
    if !mobileconfig_path.is_file() {
        if let Some(parent) = mobileconfig_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let profile = build_mobileconfig(&ca_der)?;
        std::fs::write(&mobileconfig_path, profile)
            .with_context(|| format!("写入 {} 失败", mobileconfig_path.display()))?;
        generated = true;
    }

    Ok(Material {
        generated,
        new_ca,
        note,
    })
}

fn generate_ca() -> anyhow::Result<(String, String, Vec<u8>)> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, CA_CN);
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.key_identifier_method = KeyIdMethod::Sha256;
    params.not_before = date_days_from_now(-1);
    params.not_after = date_days_from_now(CA_CERT_DAYS);

    let key = generate_key()?;
    let cert = params.self_signed(&key)?;
    let key_pem = key.serialize_pem();
    let cert_pem = cert.pem();
    Ok((key_pem, cert_pem, cert.der().to_vec()))
}

fn generate_leaf(
    issuer: &Issuer<'_, KeyPair>,
    hosts: &ResolvedHosts,
) -> anyhow::Result<(String, String)> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, SERVER_CN);
    params.distinguished_name = name;
    params.subject_alt_names = build_san(hosts)?;
    params.use_authority_key_identifier_extension = true;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = date_days_from_now(-1);
    params.not_after = date_days_from_now(SERVER_CERT_DAYS);

    let key = generate_key()?;
    let cert = params.signed_by(&key, issuer)?;
    Ok((key.serialize_pem(), cert.pem()))
}

fn build_san(hosts: &ResolvedHosts) -> anyhow::Result<Vec<SanType>> {
    let mut sans = vec![
        SanType::DnsName(
            "localhost"
                .try_into()
                .context("localhost 应能作为 DNS 名")?,
        ),
        SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        SanType::IpAddress(IpAddr::V6(Ipv6Addr::LOCALHOST)),
    ];
    for entry in &hosts.sans {
        if let Some(text) = entry.strip_prefix("ip:") {
            let address: IpAddr = text
                .parse()
                .with_context(|| format!("证书 SAN 里的 IP 不合法：{text}"))?;
            sans.push(SanType::IpAddress(address));
        } else if let Some(text) = entry.strip_prefix("dns:") {
            let dns = text
                .try_into()
                .with_context(|| format!("证书 SAN 里的主机名不合法：{text}"))?;
            sans.push(SanType::DnsName(dns));
        }
    }
    sans.dedup();
    Ok(sans)
}

/// 证书 SAN 的比较用规范名：`dns:localhost` / `ip:192.168.1.20` / `ip:::1`。
fn canonical_names(hosts: &ResolvedHosts) -> Vec<String> {
    let mut names = vec![
        "dns:localhost".to_string(),
        "ip:127.0.0.1".to_string(),
        "ip:::1".to_string(),
    ];
    for entry in &hosts.sans {
        if !names.contains(entry) {
            names.push(entry.clone());
        }
    }
    names
}

fn desired_names(hosts: &ResolvedHosts) -> Vec<String> {
    canonical_names(hosts)
}

/// 是否需要用原 CA 重签叶证书：
/// - 无法解析 / 已过期 → 重签（自愈）；
/// - `regenerate_on_ip_change` 打开且证书缺当前地址 → 重签；
/// - 否则保留（即使证书里还有别的旧地址，也只在必要时轮换）。
fn leaf_needs_reissue(cert_path: &Path, wanted: &[String], regenerate: bool) -> bool {
    let Ok(pem) = std::fs::read_to_string(cert_path) else {
        return true;
    };
    let Some((valid, names)) = inspect_leaf(&pem) else {
        tracing::warn!(
            path = %cert_path.display(),
            "无法解析现有服务器证书，将重新签发"
        );
        return true;
    };
    if !valid {
        tracing::info!(path = %cert_path.display(), "服务器证书已过期，将重新签发");
        return true;
    }
    if !regenerate {
        return false;
    }
    let missing: Vec<&String> = wanted.iter().filter(|name| !names.contains(name)).collect();
    if missing.is_empty() {
        return false;
    }
    tracing::info!(
        path = %cert_path.display(),
        missing = %missing.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", "),
        "当前访问地址不在证书 SAN 中，将用原 CA 重签服务器证书"
    );
    true
}

/// 读取叶证书：是否在有效期内 + 已有 SAN（规范名）。
fn inspect_leaf(pem: &str) -> Option<(bool, Vec<String>)> {
    let (_, pem) = x509_parser::pem::parse_x509_pem(pem.as_bytes()).ok()?;
    let (_, certificate) = X509Certificate::from_der(pem.contents.as_slice()).ok()?;

    let mut names = Vec::new();
    if let Ok(Some(san)) = certificate.subject_alternative_name() {
        for name in &san.value.general_names {
            match name {
                GeneralName::DNSName(dns) => {
                    names.push(format!("dns:{}", dns.to_ascii_lowercase()))
                }
                // IPv4 是 4 字节、IPv6 是 16 字节；两种都要认，否则 IPv6 SAN 会被当成"缺失"而反复重签。
                GeneralName::IPAddress(bytes) if bytes.len() == 4 => names.push(format!(
                    "ip:{}.{}.{}.{}",
                    bytes[0], bytes[1], bytes[2], bytes[3]
                )),
                GeneralName::IPAddress(bytes) if bytes.len() == 16 => {
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(bytes);
                    names.push(format!("ip:{}", Ipv6Addr::from(octets)));
                }
                _ => {}
            }
        }
    }
    Some((certificate.validity().is_valid(), names))
}

fn date_days_from_now(days: i64) -> time::OffsetDateTime {
    use chrono::Datelike;
    let date = chrono::Utc::now().date_naive() + chrono::Duration::days(days);
    rcgen::date_time_ymd(date.year(), date.month() as u8, date.day() as u8)
}

fn write_pem(path: &Path, contents: &str, private: bool) -> anyhow::Result<()> {
    std::fs::write(path, contents).with_context(|| format!("写入 {} 失败", path.display()))?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        let permissions = std::fs::Permissions::from_mode(0o600);
        let _ = std::fs::set_permissions(path, permissions);
    }
    #[cfg(not(unix))]
    let _ = private;
    Ok(())
}

fn pem_to_der(pem: &str) -> anyhow::Result<Vec<u8>> {
    let (_, parsed) = x509_parser::pem::parse_x509_pem(pem.as_bytes())?;
    Ok(parsed.contents)
}

/// iOS 一键安装描述文件：把 CA（DER）嵌成 base64。
fn build_mobileconfig(ca_der: &[u8]) -> anyhow::Result<String> {
    use uuid::Uuid;

    let payload = Uuid::new_v4();
    let profile = Uuid::new_v4();
    let encoded = base64_encode(ca_der);
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key>
      <string>einsteinium-library-ca.crt</string>
      <key>PayloadContent</key>
      <data>{encoded}</data>
      <key>PayloadDescription</key>
      <string>Einsteinium Library 本地 CA 证书</string>
      <key>PayloadDisplayName</key>
      <string>{CA_CN}</string>
      <key>PayloadIdentifier</key>
      <string>local.einsteinium.library.ca.{payload}</string>
      <key>PayloadOrganization</key>
      <string>Einsteinium Library</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>{payload}</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>{CA_CN}</string>
  <key>PayloadIdentifier</key>
  <string>local.einsteinium.library.profile.{profile}</string>
  <key>PayloadOrganization</key>
  <string>Einsteinium Library</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>{profile}</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
"#
    ))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(triple >> 18) as usize & 0x3f] as char);
        out.push(TABLE[(triple >> 12) as usize & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(triple >> 6) as usize & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[triple as usize & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/elib-test-tmp");
        let dir = base.join(format!("certgen-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建测试目录失败");
        dir
    }

    fn config_in(dir: &Path, public_host: &str, auto_generate: bool) -> Config {
        let mut config: Config = toml::from_str(&format!(
            r#"
[server]
http_port = 8787
https_port = 8443
public_host = "{public_host}"
cert_path = "{dir}/certs/elib-cert.pem"
key_path = "{dir}/certs/elib-key.pem"
ca_path = "{dir}/certs/elib-ca.crt"
ca_key_path = "{dir}/certs/elib-ca.key"
ca_mobileconfig_path = "{dir}/certs/elib-ca.mobileconfig"

[data]
dir = "{dir}/data"

[web]
admin_dir = "{dir}/web/admin"
mobile_dir = "{dir}/web/mobile"

[tls]
auto_generate = {}
"#,
            if auto_generate { "true" } else { "false" },
            dir = dir.display().to_string().replace('\\', "/")
        ))
        .expect("测试配置解析失败");
        config.server.enable_https = true;
        config
    }

    #[test]
    fn normalises_public_host_variants() {
        assert_eq!(normalise_public_host("  192.168.1.20 "), "192.168.1.20");
        assert_eq!(
            normalise_public_host("https://192.168.1.20:8443/m/"),
            "192.168.1.20"
        );
        assert_eq!(normalise_public_host("http://elib.lan/"), "elib.lan");
        assert_eq!(normalise_public_host("elib.lan:9443"), "elib.lan");
        assert_eq!(normalise_public_host("[::1]:8443"), "[::1]");
        assert_eq!(normalise_public_host(""), "");
    }

    #[test]
    fn san_contains_loopback_and_public_host() {
        // public_host 显式指定时，SAN 只补回环（IPv4 + IPv6）与它自己。
        let ip = canonical_names(&resolve_hosts(
            "192.168.1.20",
            crate::net::AddressFamily::V6,
        ));
        assert_eq!(
            ip,
            vec!["dns:localhost", "ip:127.0.0.1", "ip:::1", "ip:192.168.1.20"]
        );
        let dns = canonical_names(&resolve_hosts("elib.lan", crate::net::AddressFamily::V6));
        assert_eq!(
            dns,
            vec!["dns:localhost", "ip:127.0.0.1", "ip:::1", "dns:elib.lan"]
        );
    }

    #[test]
    fn auto_san_covers_both_families() {
        // 未指定 public_host 时按 address_family 选主地址，另一族作为 SAN 的第二个 IP。
        let v6_preferred = resolve_hosts("", crate::net::AddressFamily::V6);
        let names = canonical_names(&v6_preferred);
        assert!(names.contains(&"dns:localhost".to_string()));
        assert!(names.contains(&"ip:127.0.0.1".to_string()));
        assert!(names.contains(&"ip:::1".to_string()));
        // 本机至少有一个地址（探测失败时退化为回环，也是 ip: 条目）。
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("ip:") && name != "ip:127.0.0.1" && name != "ip:::1")
        );
    }

    #[test]
    fn generates_ca_leaf_and_mobileconfig_once() {
        let dir = temp_dir("generate");
        let config = config_in(&dir, "192.168.1.20", true);

        let outcome = prepare(&config).expect("首次准备应成功");
        assert!(outcome.https_enabled);
        assert!(outcome.generated);
        assert!(outcome.new_ca);
        assert_eq!(outcome.host, "192.168.1.20");

        let certs = dir.join("certs");
        for name in [
            "elib-ca.crt",
            "elib-ca.key",
            "elib-cert.pem",
            "elib-key.pem",
            "elib-ca.mobileconfig",
        ] {
            assert!(certs.join(name).is_file(), "{name} 未生成");
        }

        let leaf_pem = std::fs::read_to_string(certs.join("elib-cert.pem")).unwrap();
        let (valid, names) = inspect_leaf(&leaf_pem).expect("叶证书应可解析");
        assert!(valid);
        assert!(names.contains(&"ip:192.168.1.20".to_string()));
        assert!(names.contains(&"dns:localhost".to_string()));

        // 第二次启动：什么都不该重写。
        let again = prepare(&config).expect("第二次准备应成功");
        assert!(!again.generated, "证书已存在时不应重写");
        assert!(!again.new_ca);
        assert!(again.https_enabled);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resigns_leaf_when_public_host_changes_but_keeps_ca() {
        let dir = temp_dir("rotate");
        let first = config_in(&dir, "192.168.1.20", true);
        prepare(&first).expect("首次准备失败");
        let ca_before = std::fs::read(dir.join("certs/elib-ca.crt")).unwrap();
        let leaf_before = std::fs::read(dir.join("certs/elib-cert.pem")).unwrap();

        let second = config_in(&dir, "192.168.1.99", true);
        let outcome = prepare(&second).expect("地址变化后应能重签");
        assert!(outcome.generated);
        assert!(!outcome.new_ca, "地址变化只重签叶证书，不应换 CA");

        let ca_after = std::fs::read(dir.join("certs/elib-ca.crt")).unwrap();
        let leaf_after = std::fs::read(dir.join("certs/elib-cert.pem")).unwrap();
        assert_eq!(ca_before, ca_after, "CA 不应变化");
        assert_ne!(leaf_before, leaf_after, "叶证书应重签");

        let (_, names) = inspect_leaf(&String::from_utf8(leaf_after).unwrap()).unwrap();
        assert!(names.contains(&"ip:192.168.1.99".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_existing_leaf_when_regeneration_disabled() {
        let dir = temp_dir("no-rotate");
        let first = config_in(&dir, "192.168.1.20", true);
        prepare(&first).expect("首次准备失败");
        let leaf_before = std::fs::read(dir.join("certs/elib-cert.pem")).unwrap();

        let mut second = config_in(&dir, "192.168.1.99", true);
        second.tls.regenerate_on_ip_change = false;
        let outcome = prepare(&second).expect("准备失败");
        assert!(!outcome.generated, "关闭重签后不应改动文件");
        assert_eq!(
            leaf_before,
            std::fs::read(dir.join("certs/elib-cert.pem")).unwrap()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_generate_false_never_touches_disk() {
        let dir = temp_dir("off");
        let config = config_in(&dir, "192.168.1.20", false);
        let outcome = prepare(&config).expect("准备失败");

        assert!(!outcome.https_enabled, "没有证书时不应启用 HTTPS");
        assert!(!outcome.generated);
        assert!(
            !dir.join("certs").exists(),
            "auto_generate=false 时不应创建任何文件"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobileconfig_embeds_ca_and_uuids() {
        let der = vec![0x30u8, 0x03, 0x02, 0x01, 0x01];
        let profile = build_mobileconfig(&der).expect("生成描述文件失败");
        assert!(profile.contains("com.apple.security.root"));
        assert!(profile.contains("local.einsteinium.library.profile."));
        assert!(profile.contains(&base64_encode(&der)));

        // base64 编码与标准实现一致（含 padding 分支）。
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    }

    /// 返回 (签名算法 OID, 公钥算法 OID)。
    fn algorithms(pem: &str) -> (String, String) {
        let (_, pem) = x509_parser::pem::parse_x509_pem(pem.as_bytes()).expect("PEM 解析失败");
        let (_, certificate) =
            X509Certificate::from_der(pem.contents.as_slice()).expect("DER 解析失败");
        (
            certificate.signature_algorithm.algorithm.to_id_string(),
            certificate.public_key().algorithm.algorithm.to_id_string(),
        )
    }

    #[test]
    fn uses_p256_with_sha256() {
        const ECDSA_WITH_SHA256: &str = "1.2.840.10045.4.3.2";
        const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";

        let dir = temp_dir("p256");
        let config = config_in(&dir, "192.168.1.20", true);
        prepare(&config).expect("生成证书失败");

        let ca_pem = std::fs::read_to_string(dir.join("certs/elib-ca.crt")).unwrap();
        let leaf_pem = std::fs::read_to_string(dir.join("certs/elib-cert.pem")).unwrap();

        let (ca_sig, ca_key) = algorithms(&ca_pem);
        assert_eq!(
            ca_sig, ECDSA_WITH_SHA256,
            "CA 必须用 ECDSA P-256 + SHA-256 签发"
        );
        assert_eq!(ca_key, EC_PUBLIC_KEY);

        let (leaf_sig, leaf_key) = algorithms(&leaf_pem);
        assert_eq!(
            leaf_sig, ECDSA_WITH_SHA256,
            "叶证书必须用 ECDSA P-256 + SHA-256 签发"
        );
        assert_eq!(leaf_key, EC_PUBLIC_KEY, "叶证书公钥必须是 EC（P-256）");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
