use anyhow::bail;
use serde_json::{Map, Value, json};

use tokio::sync::mpsc;

use crate::McpServer;

const DEFAULT_TOOL_LIMIT: u64 = 20;
const MAX_TOOL_LIMIT: u64 = 100;
const DEFAULT_COPIES: u64 = 1;
const MAX_COPIES: u64 = 100;
const BOOKS_PATH: &str = "/api/v1/books";
const TAGS_PATH: &str = "/api/v1/tags";

pub(crate) fn tool_definitions() -> Vec<Value> {
    vec![
        search_tool(),
        get_book_tool(),
        create_book_tool(),
        add_copies_tool(),
        update_book_tool(),
        list_tags_tool(),
    ]
}

fn search_tool() -> Value {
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
    })
}

fn get_book_tool() -> Value {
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
    })
}

fn create_book_tool() -> Value {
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
    })
}

fn add_copies_tool() -> Value {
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
    })
}

fn update_book_tool() -> Value {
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
    })
}

fn list_tags_tool() -> Value {
    json!({
        "name": "list_tags",
        "description": "列出馆藏中已有的类型标签。",
        "inputSchema": {"type": "object", "properties": {}}
    })
}

#[derive(Clone)]
pub(crate) struct ProgressSink {
    pub(crate) token: Value,
    pub(crate) sender: mpsc::Sender<Value>,
}

impl ProgressSink {
    fn report(&self, progress: u64, total: u64, message: &str) {
        let notification = json!({
            "jsonrpc": "2.0",
            "method": "notifications/progress",
            "params": {
                "progressToken": self.token,
                "progress": progress,
                "total": total,
                "message": message,
            }
        });
        let _ = self.sender.try_send(notification);
    }
}

pub(crate) async fn call_tool(
    server: &McpServer,
    name: &str,
    args: &Value,
    progress: Option<ProgressSink>,
) -> anyhow::Result<Value> {
    match name {
        "search_books" => search_books(server, args).await,
        "get_book" => get_book(server, args).await,
        "create_book_from_isbn" => create_book(server, args, progress).await,
        "add_book_copies" => add_copies(server, args, progress).await,
        "update_book" => update_book(server, args).await,
        "list_tags" => server.get(TAGS_PATH, &[]).await,
        other => bail!("未知工具: {other}"),
    }
}

async fn search_books(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let tag = args.get("tag").and_then(Value::as_str).unwrap_or("");
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TOOL_LIMIT)
        .clamp(1, MAX_TOOL_LIMIT);
    let limit_text = limit.to_string();
    let value = server
        .get(
            BOOKS_PATH,
            &[("q", query), ("tag", tag), ("limit", &limit_text)],
        )
        .await?;
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|item| item.get("book").cloned().unwrap_or(item))
        .collect::<Vec<_>>();
    Ok(json!({"items": items}))
}

async fn get_book(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let id = args.get("id").and_then(Value::as_str);
    let isbn = args.get("isbn").and_then(Value::as_str);
    if let Some(id) = id {
        return server
            .get(&format!("{BOOKS_PATH}/{id}"), &[])
            .await
            .map_err(|error| anyhow::anyhow!("书目不存在: {error}"));
    }
    let Some(isbn) = isbn else {
        bail!("需要 id 或 isbn");
    };
    let value = server
        .get(BOOKS_PATH, &[("q", isbn), ("limit", "100")])
        .await?;
    let books = value
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    books
        .into_iter()
        .map(|item| item.get("book").cloned().unwrap_or(item))
        .find(|book| book.get("isbn13").and_then(Value::as_str) == Some(isbn))
        .ok_or_else(|| anyhow::anyhow!("书目不存在"))
}

async fn create_book(
    server: &McpServer,
    args: &Value,
    progress: Option<ProgressSink>,
) -> anyhow::Result<Value> {
    let isbn = args
        .get("isbn")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("缺少 isbn"))?;
    let copies = args
        .get("copies")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_COPIES)
        .clamp(1, MAX_COPIES);
    if let Some(sink) = &progress {
        sink.report(0, copies, "正在查询/采编 ISBN");
    }
    let response = server
        .post(
            "/api/v1/books/from-isbn",
            json!({"isbn": isbn, "add_copy": false}),
        )
        .await?;
    let created = response
        .get("created")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut book = response
        .get("book")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("采编响应缺少 book"))?;
    let mut copies_added = 0;
    if created {
        let id = book
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("采编响应缺少 book.id"))?;
        for _ in 1..copies {
            book = server
                .post(&format!("{BOOKS_PATH}/{id}/copies"), json!({}))
                .await?;
            copies_added += 1;
            if let Some(sink) = &progress {
                sink.report(copies_added + 1, copies, "正在增加馆藏");
            }
        }
    }
    if let Some(sink) = &progress {
        sink.report(copies, copies, "采编完成");
    }
    Ok(json!({
        "created": created,
        "copies_added": copies_added,
        "book": book
    }))
}

async fn add_copies(
    server: &McpServer,
    args: &Value,
    progress: Option<ProgressSink>,
) -> anyhow::Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("缺少 id"))?;
    let count = args
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_COPIES)
        .clamp(1, MAX_COPIES);
    let mut book = Value::Null;
    for index in 0..count {
        book = server
            .post(&format!("{BOOKS_PATH}/{id}/copies"), json!({}))
            .await?;
        if let Some(sink) = &progress {
            sink.report(index + 1, count, "正在增加馆藏");
        }
    }
    Ok(json!({"copies_added": count, "book": book}))
}

async fn update_book(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("缺少 id"))?;
    let mut body = Map::new();
    for key in ["title", "subtitle", "authors", "publisher"] {
        if let Some(value) = args.get(key) {
            body.insert(key.to_string(), value.clone());
        }
    }
    for key in ["published_year", "pages", "price", "summary", "tags"] {
        if let Some(value) = args.get(key) {
            body.insert(key.to_string(), value.clone());
        }
    }
    server
        .patch(&format!("{BOOKS_PATH}/{id}"), Value::Object(body))
        .await
}
