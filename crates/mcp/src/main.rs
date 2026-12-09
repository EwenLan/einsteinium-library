//! Einsteinium Library 的 MCP stdio server。
//!
//! 只暴露书目查询/采编/编辑/增藏工具；没有账号管理、借出、归还、保留工具。
//! 启动：`cargo run -p elib-mcp -- --config config.toml`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use elib_app::{
    BookRepository, BookUpdate, CatalogService, MetadataCache, MetadataProvider, MetadataService,
};
use elib_domain::Book;
use elib_infra::{
    DoubanProvider, GoogleBooksProvider, OpenLibraryProvider, SqliteBookRepository,
    SqliteMetadataCache, SystemClock,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const SERVER_NAME: &str = "elib-catalog";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
struct Cli {
    /// TOML 配置路径（默认当前目录 config.toml）
    #[arg(long, default_value = "config.toml")]
    config: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Config {
    data: DataConfig,
    #[serde(default)]
    metadata: MetadataConfig,
}

#[derive(Debug, Deserialize)]
struct DataConfig {
    dir: String,
}

#[derive(Debug, Deserialize)]
struct MetadataConfig {
    #[serde(default = "default_providers")]
    providers: Vec<String>,
    #[serde(default)]
    proxy_url: Option<String>,
    #[serde(default)]
    google_api_key: Option<String>,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
    #[serde(default = "default_ttl_days")]
    cache_ttl_days: i64,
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

fn default_providers() -> Vec<String> {
    vec![
        "google_books".into(),
        "open_library".into(),
        "douban".into(),
    ]
}
fn default_timeout() -> u64 {
    15
}
fn default_ttl_days() -> i64 {
    30
}

struct McpServer {
    catalog: Arc<CatalogService>,
    repository: Arc<dyn BookRepository>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let path = Cli::parse().config;
    let contents = std::fs::read_to_string(&path)
        .with_context(|| format!("读取配置 {} 失败", path.display()))?;
    let config: Config =
        toml::from_str(&contents).with_context(|| format!("解析配置 {} 失败", path.display()))?;

    let pool = open_pool(&config).await?;
    let timeout = Duration::from_secs(config.metadata.timeout_seconds);
    let direct = build_client(None, timeout)?;
    let proxied = build_client(config.metadata.proxy_url.as_deref(), timeout)?;

    let mut providers: Vec<Arc<dyn MetadataProvider>> = Vec::new();
    for name in &config.metadata.providers {
        let provider: Arc<dyn MetadataProvider> = match name.as_str() {
            "douban" => Arc::new(DoubanProvider::new(direct.clone())),
            "google_books" => Arc::new(GoogleBooksProvider::new(
                proxied.clone(),
                config
                    .metadata
                    .google_api_key
                    .clone()
                    .or_else(|| std::env::var("GOOGLE_BOOKS_API_KEY").ok()),
            )),
            "open_library" => Arc::new(OpenLibraryProvider::new(proxied.clone())),
            other => anyhow::bail!("未知的书目源: {other}"),
        };
        providers.push(provider);
    }
    if providers.is_empty() {
        anyhow::bail!("[metadata].providers 为空");
    }

    let cache: Arc<dyn MetadataCache> = Arc::new(SqliteMetadataCache::new(pool.clone()));
    let metadata = Arc::new(MetadataService::new(
        providers,
        cache,
        Arc::new(SystemClock),
        chrono::Duration::days(config.metadata.cache_ttl_days),
    ));
    let repository: Arc<dyn BookRepository> = Arc::new(SqliteBookRepository::new(pool));
    let catalog = Arc::new(CatalogService::new(
        metadata,
        repository.clone(),
        Arc::new(SystemClock),
    ));

    let server = McpServer {
        catalog,
        repository,
    };
    run_stdio(server).await
}

async fn open_pool(config: &Config) -> anyhow::Result<sqlx::SqlitePool> {
    let data_dir = PathBuf::from(&config.data.dir);
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("创建数据目录 {} 失败", data_dir.display()))?;
    let database_path = data_dir.join("elib-demo.db");
    let options = SqliteConnectOptions::new()
        .filename(&database_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .context("连接 SQLite 失败")?;
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .context("执行数据库迁移失败")?;
    Ok(pool)
}

fn build_client(proxy_url: Option<&str>, timeout: Duration) -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .user_agent("einsteinium-library-mcp/0.1");
    if let Some(raw) = proxy_url.map(str::trim).filter(|value| !value.is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(raw).context("代理地址无效")?);
    }
    builder.build().context("创建 HTTP 客户端失败")
}

async fn run_stdio(server: McpServer) -> anyhow::Result<()> {
    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                let response = rpc_error(Value::Null, -32700, &format!("JSON 解析失败: {error}"));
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

        let response = match handle_request(&server, method, request.get("params")).await {
            Ok(result) => rpc_success(id, result),
            Err(error) => rpc_error(id, -32603, &error.to_string()),
        };
        write_message(&mut stdout, &response).await?;
    }

    Ok(())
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
) -> anyhow::Result<Value> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION}
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tool_definitions()})),
        "tools/call" => {
            let params = params.cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let result = call_tool(server, name, &args).await;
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

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "search_books",
            "description": "搜索馆藏书目；可按关键词和类型标签过滤，返回馆藏/可借/借出/保留数量。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "书名、作者、ISBN、出版社或标签"},
                    "tag": {"type": "string", "description": "精确类型标签，如 数学"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 100}
                }
            }
        }),
        json!({
            "name": "get_book",
            "description": "按书目 ID 或 ISBN 获取书目详情与馆藏数量。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "isbn": {"type": "string"}
                }
            }
        }),
        json!({
            "name": "create_book_from_isbn",
            "description": "按 ISBN 采编新书目（需要外部书目源）。已存在时不重复创建。",
            "inputSchema": {
                "type": "object",
                "required": ["isbn"],
                "properties": {
                    "isbn": {"type": "string"},
                    "copies": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1}
                }
            }
        }),
        json!({
            "name": "add_book_copies",
            "description": "为已有书目增加馆藏册数。",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": {"type": "string"},
                    "count": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1}
                }
            }
        }),
        json!({
            "name": "update_book",
            "description": "编辑书目的题名、副题名、作者、出版社、出版年、页数、价格、简介和类型标签。",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": {"type": "string"},
                    "title": {"type": "string"},
                    "subtitle": {"type": ["string", "null"]},
                    "authors": {"type": "array", "items": {"type": "string"}},
                    "publisher": {"type": ["string", "null"]},
                    "published_year": {"type": ["integer", "null"]},
                    "pages": {"type": ["integer", "null"]},
                    "price": {"type": ["string", "null"]},
                    "summary": {"type": ["string", "null"]},
                    "tags": {"type": "array", "items": {"type": "string"}}
                }
            }
        }),
        json!({
            "name": "list_tags",
            "description": "列出馆藏中已有的类型标签。",
            "inputSchema": {"type": "object", "properties": {}}
        }),
    ]
}

async fn call_tool(server: &McpServer, name: &str, args: &Value) -> anyhow::Result<Value> {
    match name {
        "search_books" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let tag = args.get("tag").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 100) as u32;
            let books = server.catalog.search(query, tag, limit).await?;
            Ok(json!({"items": books}))
        }
        "get_book" => {
            let id = args.get("id").and_then(Value::as_str);
            let isbn = args.get("isbn").and_then(Value::as_str);
            let book = if let Some(id) = id {
                server.repository.find_by_id(id).await?
            } else if let Some(isbn) = isbn {
                server.repository.find_by_isbn(isbn).await?
            } else {
                anyhow::bail!("需要 id 或 isbn");
            };
            match book {
                Some(book) => Ok(json!(book)),
                None => anyhow::bail!("书目不存在"),
            }
        }
        "create_book_from_isbn" => {
            let isbn = args
                .get("isbn")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("缺少 isbn"))?;
            let copies = args
                .get("copies")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 100);
            let outcome = server.catalog.create_from_isbn(isbn).await?;
            let created = outcome.created();
            let mut book = outcome.book().clone();
            if created {
                for _ in 1..copies {
                    book = server.catalog.add_copy(&book.id).await?;
                }
            }
            Ok(json!({
                "created": created,
                "copies_added": if created { copies } else { 0 },
                "book": book
            }))
        }
        "add_book_copies" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("缺少 id"))?;
            let count = args
                .get("count")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 100);
            let mut book: Book = server
                .repository
                .find_by_id(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("书目不存在"))?;
            for _ in 0..count {
                book = server.catalog.add_copy(id).await?;
            }
            Ok(json!({"copies_added": count, "book": book}))
        }
        "update_book" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("缺少 id"))?;
            let update = BookUpdate {
                title: args
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                subtitle: nullable_string(args, "subtitle"),
                authors: args.get("authors").and_then(Value::as_array).map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                }),
                publisher: nullable_string(args, "publisher"),
                published_year: nullable_i32(args, "published_year"),
                pages: nullable_i32(args, "pages"),
                price: nullable_string(args, "price"),
                summary: nullable_string(args, "summary"),
                tags: args.get("tags").and_then(Value::as_array).map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                }),
            };
            let book = server.catalog.update_book(id, update).await?;
            Ok(json!(book))
        }
        "list_tags" => Ok(json!({"items": server.catalog.list_tags().await?})),
        other => anyhow::bail!("未知工具: {other}"),
    }
}

fn nullable_string(args: &Value, key: &str) -> Option<Option<String>> {
    match args.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(value)) => Some(Some(value.clone())),
        Some(_) => Some(None),
    }
}

fn nullable_i32(args: &Value, key: &str) -> Option<Option<i32>> {
    match args.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(value.as_i64().and_then(|n| i32::try_from(n).ok())),
    }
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
