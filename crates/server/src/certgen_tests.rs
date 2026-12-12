use super::hosts::normalise_public_host;
use super::mobileconfig::base64_encode;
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
