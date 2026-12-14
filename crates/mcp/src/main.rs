//! Einsteinium Library 的 MCP stdio server。
//!
//! 只做 stdio JSON-RPC 适配；实际的采编/查询通过 `elib serve` 本地 HTTP API 完成，
//! 不打开 SQLite、不启动 Worker。启动：`ELIB_MCP_TOKEN=... cargo run -p elib-mcp -- --config config.toml`

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Parser;
use reqwest::{Client, Method, Url, header};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

#[path = "tools.rs"]
mod tools;

use tools::{ProgressSink, call_tool, tool_definitions};

const SERVER_NAME: &str = "elib-catalog";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INTERNAL_ERROR: i64 = -32603;
const DEFAULT_BASE_URL: &str = "https://127.0.0.1:8443";
const MCP_TOKEN_ENV: &str = "ELIB_MCP_TOKEN";

#[derive(Parser)]
struct Cli {
    /// TOML 配置路径（默认当前目录 config.toml）
    #[arg(long, default_value = "config.toml")]
    config: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Config {
    #[serde(default)]
    mcp: McpConfig,
}

#[derive(Debug, Default, Deserialize)]
struct McpConfig {
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    ca_path: Option<String>,
}

pub(crate) struct McpServer {
    client: Client,
    base_url: String,
    token: String,
}

impl McpServer {
    pub(crate) async fn get(&self, path: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
        let url = self.url(path, query)?;
        self.send(Method::GET, url, None).await
    }

    pub(crate) async fn post(&self, path: &str, body: Value) -> anyhow::Result<Value> {
        let url = self.url(path, &[])?;
        self.send(Method::POST, url, Some(body)).await
    }

    pub(crate) async fn patch(&self, path: &str, body: Value) -> anyhow::Result<Value> {
        let url = self.url(path, &[])?;
        self.send(Method::PATCH, url, Some(body)).await
    }

    fn url(&self, path: &str, query: &[(&str, &str)]) -> anyhow::Result<Url> {
        let mut url = Url::parse(&format!("{}{}", self.base_url, path))
            .with_context(|| format!("拼接 API 地址失败: {path}"))?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    async fn send(&self, method: Method, url: Url, body: Option<Value>) -> anyhow::Result<Value> {
        let mut request = self
            .client
            .request(method, url)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT, "application/json");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.context("调用 elib serve API 失败")?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| {
                    value
                        .get("detail")
                        .or_else(|| value.get("title"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or(text);
            bail!("elib serve API {status}: {detail}");
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).context("解析 elib serve API 响应失败")
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let config = load_config()?;
    let server = build_server(&config).await?;
    run_stdio(server).await
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();
}

fn load_config() -> anyhow::Result<Config> {
    let path = Cli::parse().config;
    let contents = std::fs::read_to_string(&path)
        .with_context(|| format!("读取配置 {} 失败", path.display()))?;
    toml::from_str(&contents).with_context(|| format!("解析配置 {} 失败", path.display()))
}

async fn build_server(config: &Config) -> anyhow::Result<McpServer> {
    let token = std::env::var(MCP_TOKEN_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            let value = config.mcp.token.trim().to_string();
            (!value.is_empty()).then_some(value)
        })
        .context("未配置 MCP 服务令牌：设置 ELIB_MCP_TOKEN 或 [mcp].token")?;
    let base_url = if config.mcp.base_url.trim().is_empty() {
        DEFAULT_BASE_URL.to_string()
    } else {
        config.mcp.base_url.trim().trim_end_matches('/').to_string()
    };
    let mut builder = Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .user_agent("einsteinium-library-mcp/0.2");
    if let Some(path) = config
        .mcp
        .ca_path
        .as_deref()
        .filter(|path| !path.is_empty())
    {
        let pem = std::fs::read(path).with_context(|| format!("读取 MCP CA 证书 {path} 失败"))?;
        let certificate = reqwest::Certificate::from_pem(&pem)
            .with_context(|| format!("解析 MCP CA 证书 {path} 失败"))?;
        builder = builder.add_root_certificate(certificate);
    } else {
        // 默认 127.0.0.1 自签证书；生产可配置 ca_path 校验。
        builder = builder.danger_accept_invalid_certs(true);
    }
    let client = builder.build().context("创建 MCP HTTP 客户端失败")?;
    Ok(McpServer {
        client,
        base_url,
        token,
    })
}

async fn run_stdio(server: McpServer) -> anyhow::Result<()> {
    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();
    let (progress_tx, mut progress_rx) = mpsc::channel::<Value>(32);

    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                let response = rpc_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    &format!("JSON 解析失败: {error}"),
                );
                write_message(&mut stdout, &response).await?;
                continue;
            }
        };

        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        if method.starts_with("notifications/") {
            continue;
        }
        if method == "exit" {
            break;
        }

        let params = request.get("params");
        let progress = progress_token(params).map(|token| ProgressSink {
            token,
            sender: progress_tx.clone(),
        });
        let mut future = Box::pin(handle_request(&server, method, params, progress));
        let response = loop {
            tokio::select! {
                result = &mut future => {
                    while let Ok(notification) = progress_rx.try_recv() {
                        write_message(&mut stdout, &notification).await?;
                    }
                    break result;
                }
                Some(notification) = progress_rx.recv() => {
                    write_message(&mut stdout, &notification).await?;
                }
            }
        };
        let response = match response {
            Ok(result) => rpc_success(id, result),
            Err(error) => rpc_error(id, JSONRPC_INTERNAL_ERROR, &error.to_string()),
        };
        write_message(&mut stdout, &response).await?;
    }

    Ok(())
}

fn progress_token(params: Option<&Value>) -> Option<Value> {
    let params = params?;
    params
        .get("_meta")
        .and_then(|meta| meta.get("progressToken"))
        .cloned()
        .or_else(|| params.get("progressToken").cloned())
}

async fn write_message(stdout: &mut tokio::io::Stdout, value: &Value) -> anyhow::Result<()> {
    stdout
        .write_all(serde_json::to_string(value)?.as_bytes())
        .await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}

fn rpc_success(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0", "id": id, "result": result})
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id": id, "error":{"code":code,"message":message}})
}

async fn handle_request(
    server: &McpServer,
    method: &str,
    params: Option<&Value>,
    progress: Option<ProgressSink>,
) -> anyhow::Result<Value> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION}
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tool_definitions()})),
        "tools/call" => {
            let params = params.cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let result = call_tool(server, name, &args, progress).await;
            Ok(match result {
                Ok(value) => tool_result(value, false),
                Err(error) => tool_result(json!({"error": error.to_string()}), true),
            })
        }
        "resources/list" => Ok(json!({"resources": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        "shutdown" => Ok(Value::Null),
        other => anyhow::bail!("未知 MCP 方法: {other}"),
    }
}

fn tool_result(value: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    json!({
        "content": [{"type": "text", "text": text}],
        "isError": is_error
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_do_not_expose_accounts_or_loans() {
        let names: Vec<String> = tool_definitions()
            .into_iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        assert_eq!(
            names,
            vec![
                "search_books",
                "get_book",
                "create_book_from_isbn",
                "add_book_copies",
                "update_book",
                "list_tags"
            ]
        );
        assert!(!names.iter().any(|name| {
            name.contains("account")
                || name.contains("loan")
                || name.contains("reserve")
                || name.contains("user")
        }));
    }
}
