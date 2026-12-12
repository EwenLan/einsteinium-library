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

#[path = "certgen_hosts.rs"]
mod hosts;
#[path = "certgen_mobileconfig.rs"]
mod mobileconfig;

use hosts::{ResolvedHosts, resolve_hosts};
use mobileconfig::build_mobileconfig;

const SERVER_CERT_DAYS: i64 = 825;
const CA_CERT_DAYS: i64 = 3650;
const SERVER_CN: &str = "einsteinium-library";
pub(super) const CA_CN: &str = "Einsteinium Library CA";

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
    let secondary = hosts.secondary.clone();
    if !config.tls.auto_generate {
        return Ok(prepare_external(config, host, secondary));
    }
    if !config.server.enable_https {
        return Ok(https_disabled(host, secondary));
    }
    match ensure_material(config, &hosts) {
        Ok(material) => Ok(TlsOutcome {
            https_enabled: true,
            host,
            secondary_host: secondary,
            generated: material.generated,
            new_ca: material.new_ca,
            note: material.note,
        }),
        Err(error) => Ok(material_failure(config, host, secondary, error)),
    }
}

fn prepare_external(config: &Config, host: String, secondary: Option<String>) -> TlsOutcome {
    let cert_path = PathBuf::from(&config.server.cert_path);
    let key_path = PathBuf::from(&config.server.key_path);
    let present = cert_path.is_file() && key_path.is_file();
    TlsOutcome {
        https_enabled: config.server.enable_https && present,
        host,
        secondary_host: secondary,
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
    }
}

fn https_disabled(host: String, secondary: Option<String>) -> TlsOutcome {
    TlsOutcome {
        https_enabled: false,
        host,
        secondary_host: secondary,
        generated: false,
        new_ca: false,
        note: Some("enable_https=false，跳过证书准备".to_string()),
    }
}

fn material_failure(
    config: &Config,
    host: String,
    secondary: Option<String>,
    error: anyhow::Error,
) -> TlsOutcome {
    let cert_path = PathBuf::from(&config.server.cert_path);
    let key_path = PathBuf::from(&config.server.key_path);
    let existing = cert_path.is_file() && key_path.is_file();
    tracing::warn!(%error, "自动准备 TLS 证书失败");
    TlsOutcome {
        https_enabled: existing,
        host,
        secondary_host: secondary,
        generated: false,
        new_ca: false,
        note: Some(format!("自动准备证书失败：{error}")),
    }
}

/// 解析对外地址：`public_host` 优先；为空时按 `address_family` 选主地址，
/// 另一族的地址作为次地址（终端里两个 URL 都打印）。
struct Material {
    generated: bool,
    new_ca: bool,
    note: Option<String>,
}

struct CertificatePaths {
    cert: PathBuf,
    key: PathBuf,
    ca: PathBuf,
    ca_key: PathBuf,
    mobileconfig: PathBuf,
}

impl CertificatePaths {
    fn from_config(config: &Config) -> Self {
        Self {
            cert: PathBuf::from(&config.server.cert_path),
            key: PathBuf::from(&config.server.key_path),
            ca: PathBuf::from(&config.server.ca_path),
            ca_key: PathBuf::from(&config.server.ca_key_path),
            mobileconfig: PathBuf::from(&config.server.ca_mobileconfig_path),
        }
    }
}

fn ensure_material(config: &Config, hosts: &ResolvedHosts) -> anyhow::Result<Material> {
    let paths = CertificatePaths::from_config(config);
    if let Some(parent) = paths.cert.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建证书目录 {} 失败", parent.display()))?;
    }
    let mut material = Material {
        generated: false,
        new_ca: false,
        note: None,
    };
    let (issuer, ca_der) = load_or_create_ca(&paths, &mut material)?;
    ensure_leaf(config, &paths, hosts, &issuer, &mut material)?;
    ensure_mobileconfig(&paths, &ca_der, &mut material)?;
    Ok(material)
}

fn load_or_create_ca(
    paths: &CertificatePaths,
    material: &mut Material,
) -> anyhow::Result<(Issuer<'static, KeyPair>, Vec<u8>)> {
    let key_pem = std::fs::read_to_string(&paths.ca_key).ok();
    let cert_pem = std::fs::read_to_string(&paths.ca).ok();
    if let (Some(key_pem), Some(cert_pem)) = (key_pem, cert_pem) {
        let key = KeyPair::from_pem(&key_pem).with_context(|| {
            format!(
                "读取 CA 私钥失败（{}）：自动生成只支持 P-256，若这是旧版脚本生成的 RSA CA，\
                 请删除 certs/ 让程序重新生成，或把 [tls].auto_generate 设为 false 自行管理证书",
                paths.ca_key.display()
            )
        })?;
        let issuer =
            Issuer::from_ca_cert_pem(&cert_pem, key).context("解析 CA 证书失败（文件可能损坏）")?;
        let der = pem_to_der(&cert_pem).context("CA 证书不是合法的 PEM")?;
        return Ok((issuer, der));
    }
    material.new_ca = true;
    material.generated = true;
    let (key_pem, cert_pem, der) = generate_ca()?;
    write_pem(&paths.ca, &cert_pem, false)?;
    write_pem(&paths.ca_key, &key_pem, true)?;
    material.note = Some("已生成新的本地 CA（手机需安装并信任一次）".to_string());
    let key = KeyPair::from_pem(&key_pem)?;
    let issuer = Issuer::from_ca_cert_pem(&cert_pem, key).context("重新解析刚生成的 CA 失败")?;
    Ok((issuer, der))
}

fn ensure_leaf(
    config: &Config,
    paths: &CertificatePaths,
    hosts: &ResolvedHosts,
    issuer: &Issuer<'_, KeyPair>,
    material: &mut Material,
) -> anyhow::Result<()> {
    let wanted = desired_names(hosts);
    let needs_leaf = match (paths.cert.is_file(), paths.key.is_file()) {
        (true, true) => {
            leaf_needs_reissue(&paths.cert, &wanted, config.tls.regenerate_on_ip_change)
        }
        _ => true,
    };
    if !needs_leaf {
        return Ok(());
    }
    let (key_pem, cert_pem) = generate_leaf(issuer, hosts)?;
    write_pem(&paths.key, &key_pem, true)?;
    write_pem(&paths.cert, &cert_pem, false)?;
    material.generated = true;
    if material.note.is_none() {
        material.note = Some(format!("已按当前访问地址 {} 生成服务器证书", hosts.primary));
    }
    Ok(())
}

fn ensure_mobileconfig(
    paths: &CertificatePaths,
    ca_der: &[u8],
    material: &mut Material,
) -> anyhow::Result<()> {
    if paths.mobileconfig.is_file() {
        return Ok(());
    }
    if let Some(parent) = paths.mobileconfig.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let profile = build_mobileconfig(ca_der)?;
    std::fs::write(&paths.mobileconfig, profile)
        .with_context(|| format!("写入 {} 失败", paths.mobileconfig.display()))?;
    material.generated = true;
    Ok(())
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

#[cfg(test)]
#[path = "certgen_tests.rs"]
mod tests;
