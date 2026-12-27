use std::path::Path;

use elib_api::FlowConfig;
use elib_runtime::RuntimeConfig;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub server: ServerConfig,
    pub data: DataConfig,
    #[serde(default)]
    pub metadata: MetadataConfig,
    pub web: WebConfig,
    #[serde(default)]
    pub tls: TlsConfig,
    #[serde(default)]
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub mcp: McpConfig,
    #[serde(default)]
    pub flow: FlowConfig,
}

#[derive(Debug, Default, Deserialize)]
pub struct McpConfig {
    /// 本地 MCP 服务令牌；为空时读取 ELIB_MCP_TOKEN 环境变量。
    #[serde(default)]
    pub token: String,
    /// 内置 MCP HTTP 客户端访问本服务的地址；为空时按当前监听配置推导。
    #[serde(default)]
    pub base_url: String,
    /// 显式指定 CA 证书以校验自签 HTTPS；为空时对回环自签证书跳过校验。
    #[serde(default)]
    pub ca_path: String,
}

#[derive(Debug, Deserialize)]
pub struct ServerConfig {
    /// 主监听地址（IPv4 或 IPv6）。
    #[serde(default = "default_bind")]
    pub bind: String,
    /// 额外的 IPv6 监听地址（默认 `::`）；留空 = 不监听 IPv6。
    /// `bind` 本身就是 IPv6 时忽略此项。
    #[serde(default = "default_bind_ipv6")]
    pub bind_ipv6: String,
    /// 单端口模型：`enable_https = true` 时监听 `https_port`，否则监听 `http_port`。
    /// 两个端口都参与校验，但只有实际启用的那个会被监听与放行。
    pub http_port: u16,
    pub https_port: u16,
    #[serde(default = "default_true")]
    pub enable_https: bool,
    /// 默认单端口 HTTPS，Cookie 一律加 `Secure`；
    /// 只有把 `enable_https` 关掉才需要设成 false。
    #[serde(default = "default_true")]
    pub cookie_secure: bool,
    /// 手机访问用的地址（IP 或主机名）。空 = 启动时自动探测本机地址。
    /// 它同时决定证书 SAN、二维码 / `/setup` 页里给出的 URL。
    #[serde(default)]
    pub public_host: String,
    /// `public_host` 为空时，二维码 / 主地址用哪一族：`ipv6`（默认）或 `ipv4`。
    #[serde(default = "default_address_family")]
    pub address_family: String,
    pub cert_path: String,
    pub key_path: String,
    #[serde(default = "default_ca_path")]
    pub ca_path: String,
    #[serde(default = "default_ca_key_path")]
    pub ca_key_path: String,
    #[serde(default = "default_ca_mobileconfig_path")]
    pub ca_mobileconfig_path: String,
    /// 仅 Windows：启动时确保防火墙入站规则放行 HTTP/HTTPS 端口（需要管理员权限）。
    /// 其他平台忽略。
    #[serde(default = "default_true")]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub manage_firewall: bool,
    /// 仅 Windows：入站规则生效的网络配置文件（`any` / `private,domain` / `public` …）。
    #[serde(default = "default_firewall_profile")]
    pub firewall_profile: String,
}

/// TLS 证书生成参数。
#[derive(Debug, Deserialize)]
pub struct TlsConfig {
    /// 证书缺失时自动生成；`false` = 使用外部签发的证书，不做任何探测或重签。
    #[serde(default = "default_true")]
    pub auto_generate: bool,
    /// 启动时若当前访问地址不在证书 SAN 里，自动用原 CA 重签服务器证书。
    #[serde(default = "default_true")]
    pub regenerate_on_ip_change: bool,
}

impl Default for TlsConfig {
    fn default() -> Self {
        Self {
            auto_generate: true,
            regenerate_on_ip_change: true,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct DataConfig {
    pub dir: String,
    /// SQLite 读连接池上限；写事务由 DbActor 串行化。
    #[serde(default = "default_db_max_connections")]
    pub max_connections: u32,
}

fn default_db_max_connections() -> u32 {
    16
}

#[derive(Debug, Deserialize)]
pub struct MetadataConfig {
    #[serde(default = "default_providers")]
    pub providers: Vec<String>,
    /// 仅用于 Google Books / Open Library；豆瓣始终直连。
    #[serde(default)]
    pub proxy_url: Option<String>,
    /// Google Books API key；为空则匿名请求（当前会 429）。
    #[serde(default)]
    pub google_api_key: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default = "default_ttl_days")]
    pub cache_ttl_days: i64,
}

impl Default for MetadataConfig {
    fn default() -> Self {
        Self {
            providers: default_providers(),
            proxy_url: None,
            google_api_key: None,
            timeout_seconds: default_timeout(),
            cache_ttl_days: default_ttl_days(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct WebConfig {
    pub admin_dir: String,
    pub mobile_dir: String,
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let contents = std::fs::read_to_string(path)
            .map_err(|error| anyhow::anyhow!("读取配置 {} 失败: {error}", path.display()))?;
        let config: Self = toml::from_str(&contents)
            .map_err(|error| anyhow::anyhow!("解析配置 {} 失败: {error}", path.display()))?;
        if config.server.http_port == 0 || config.server.https_port == 0 {
            anyhow::bail!("端口不能为 0");
        }
        // 提前校验地址族，避免服务起来后才发现配错。
        crate::net::AddressFamily::parse(&config.server.address_family)?;
        config
            .flow
            .validate()
            .map_err(|message| anyhow::anyhow!(message))?;
        Ok(config)
    }
}

fn default_bind() -> String {
    "0.0.0.0".to_string()
}

fn default_bind_ipv6() -> String {
    "::".to_string()
}

fn default_address_family() -> String {
    "ipv6".to_string()
}

fn default_true() -> bool {
    true
}

fn default_ca_path() -> String {
    "certs/elib-ca.crt".to_string()
}

fn default_ca_key_path() -> String {
    "certs/elib-ca.key".to_string()
}

fn default_ca_mobileconfig_path() -> String {
    "certs/elib-ca.mobileconfig".to_string()
}

fn default_firewall_profile() -> String {
    // Windows 常把陌生 Wi-Fi 标记为"公用网络"；默认 any 才能让手机连通。
    "any".to_string()
}

fn default_providers() -> Vec<String> {
    vec![
        "google_books".to_string(),
        "open_library".to_string(),
        "douban".to_string(),
    ]
}

const DEFAULT_METADATA_TIMEOUT_SECONDS: u64 = 10;
const DEFAULT_CACHE_TTL_DAYS: i64 = 30;

fn default_timeout() -> u64 {
    DEFAULT_METADATA_TIMEOUT_SECONDS
}

fn default_ttl_days() -> i64 {
    DEFAULT_CACHE_TTL_DAYS
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
[server]
http_port = 8787
https_port = 8443
cert_path = "certs/elib-cert.pem"
key_path = "certs/elib-key.pem"

[data]
dir = "data"

[web]
admin_dir = "apps/admin-web/dist"
mobile_dir = "apps/mobile-web/dist"
"#;

    #[test]
    fn old_config_without_tls_section_still_loads() {
        let config: Config = toml::from_str(MINIMAL).expect("旧配置必须仍可解析");
        assert!(
            config.server.public_host.is_empty(),
            "public_host 默认空 = 自动探测"
        );
        assert_eq!(config.server.ca_path, "certs/elib-ca.crt");
        assert_eq!(config.server.ca_key_path, "certs/elib-ca.key");
        assert!(config.tls.auto_generate);
        assert!(config.tls.regenerate_on_ip_change);
        assert_eq!(config.server.http_port, 8787);
        assert_eq!(config.server.bind, "0.0.0.0");
    }

    #[test]
    fn tls_section_overrides_defaults() {
        let raw =
            format!("{MINIMAL}\n[tls]\nauto_generate = false\nregenerate_on_ip_change = false\n");
        let config: Config = toml::from_str(&raw).expect("解析失败");
        assert!(!config.tls.auto_generate);
        assert!(!config.tls.regenerate_on_ip_change);
    }

    #[test]
    fn public_host_is_read_verbatim() {
        let raw = MINIMAL.replace("cert_path", "public_host = \"192.168.1.20\"\ncert_path");
        let config: Config = toml::from_str(&raw).expect("解析失败");
        assert_eq!(config.server.public_host, "192.168.1.20");
    }
}
