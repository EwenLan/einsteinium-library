use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub server: ServerConfig,
    pub data: DataConfig,
    #[serde(default)]
    pub metadata: MetadataConfig,
    pub web: WebConfig,
}

#[derive(Debug, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    pub http_port: u16,
    pub https_port: u16,
    #[serde(default = "default_true")]
    pub enable_https: bool,
    #[serde(default)]
    pub cookie_secure: bool,
    pub cert_path: String,
    pub key_path: String,
    #[serde(default = "default_ca_path")]
    pub ca_path: String,
    #[serde(default = "default_ca_mobileconfig_path")]
    pub ca_mobileconfig_path: String,
}

#[derive(Debug, Deserialize)]
pub struct DataConfig {
    pub dir: String,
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
        Ok(config)
    }
}

fn default_bind() -> String {
    "0.0.0.0".to_string()
}

fn default_true() -> bool {
    true
}

fn default_ca_path() -> String {
    "certs/elib-ca.crt".to_string()
}

fn default_ca_mobileconfig_path() -> String {
    "certs/elib-ca.mobileconfig".to_string()
}

fn default_providers() -> Vec<String> {
    vec![
        "google_books".to_string(),
        "open_library".to_string(),
        "douban".to_string(),
    ]
}

fn default_timeout() -> u64 {
    10
}

fn default_ttl_days() -> i64 {
    30
}
