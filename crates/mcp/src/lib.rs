//! Einsteinium Library 的 MCP 服务端库。
//!
//! MCP 通过 `elib serve` 的 `/mcp` HTTP 端点暴露；本 crate 不再包含 stdio 二进制。
//! 工具通过本地 HTTP API 完成采编/查询，不直接打开 SQLite。

use anyhow::{Context, bail};
use reqwest::{Client, Method, Url, header};
use serde_json::{Value, json};

mod http;
mod tools;

pub use http::{disabled_router, router};

use tools::{ProgressSink, call_tool, tool_definitions};

const SERVER_NAME: &str = "elib-catalog";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INTERNAL_ERROR: i64 = -32603;

pub struct McpServer {
    client: Client,
    base_url: String,
    token: String,
}

impl McpServer {
    pub fn new(client: Client, base_url: String, token: String) -> Self {
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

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

pub(crate) fn progress_token(params: Option<&Value>) -> Option<Value> {
    let params = params?;
    params
        .get("_meta")
        .and_then(|meta| meta.get("progressToken"))
        .cloned()
        .or_else(|| params.get("progressToken").cloned())
}

pub(crate) fn rpc_success(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0", "id": id, "result": result})
}

pub(crate) fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id": id, "error":{"code":code,"message":message}})
}

pub(crate) async fn handle_request(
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
        other => bail!("未知 MCP 方法: {other}"),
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
