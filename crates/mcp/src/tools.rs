use serde_json::{Value, json};

use crate::McpServer;
use elib_app::BookUpdate;
use elib_domain::Book;

const DEFAULT_TOOL_LIMIT: u64 = 20;
const MAX_TOOL_LIMIT: u64 = 100;
const DEFAULT_COPIES: u64 = 1;
const MAX_COPIES: u64 = 100;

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

pub(crate) async fn call_tool(
    server: &McpServer,
    name: &str,
    args: &Value,
) -> anyhow::Result<Value> {
    match name {
        "search_books" => search_books(server, args).await,
        "get_book" => get_book(server, args).await,
        "create_book_from_isbn" => create_book(server, args).await,
        "add_book_copies" => add_copies(server, args).await,
        "update_book" => update_book(server, args).await,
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

async fn search_books(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let tag = args.get("tag").and_then(Value::as_str);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TOOL_LIMIT)
        .clamp(1, MAX_TOOL_LIMIT) as u32;
    let books = server.catalog.search(query, tag, limit).await?;
    Ok(json!({"items": books}))
}

async fn get_book(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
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

async fn create_book(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let isbn = args
        .get("isbn")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("缺少 isbn"))?;
    let copies = args
        .get("copies")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_COPIES)
        .clamp(1, MAX_COPIES);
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

async fn add_copies(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("缺少 id"))?;
    let count = args
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_COPIES)
        .clamp(1, MAX_COPIES);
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

async fn update_book(server: &McpServer, args: &Value) -> anyhow::Result<Value> {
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
        authors: string_array(args, "authors"),
        publisher: nullable_string(args, "publisher"),
        published_year: nullable_i32(args, "published_year"),
        pages: nullable_i32(args, "pages"),
        price: nullable_string(args, "price"),
        summary: nullable_string(args, "summary"),
        tags: string_array(args, "tags"),
    };
    let book = server.catalog.update_book(id, update).await?;
    Ok(json!(book))
}

fn string_array(args: &Value, key: &str) -> Option<Vec<String>> {
    args.get(key).and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
}
