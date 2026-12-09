use async_trait::async_trait;
use elib_app::{MetadataProvider, ProviderError};
use elib_domain::BookMetadata;
use reqwest::{Client, StatusCode};
use serde_json::Value;

use crate::util::{json_string, normalize_cover_url, parse_pages, parse_year, truncate_summary};

const API_BASE: &str = "https://openlibrary.org/api/books";

pub struct OpenLibraryProvider {
    client: Client,
}

impl OpenLibraryProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl MetadataProvider for OpenLibraryProvider {
    fn name(&self) -> &'static str {
        "open_library"
    }

    async fn lookup(&self, isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
        let response = self
            .client
            .get(API_BASE)
            .query(&[
                ("bibkeys", format!("ISBN:{isbn13}")),
                ("format", "json".to_string()),
                ("jscmd", "data".to_string()),
            ])
            .send()
            .await
            .map_err(|error| ProviderError::Http(error.to_string()))?;

        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(ProviderError::Upstream(format!(
                "Open Library 返回 HTTP {}",
                response.status()
            )));
        }

        let payload: Value = response
            .json()
            .await
            .map_err(|error| ProviderError::Parse(error.to_string()))?;

        Ok(parse_open_library(&payload, isbn13))
    }
}

pub(crate) fn parse_open_library(payload: &Value, isbn13: &str) -> Option<BookMetadata> {
    let data = payload.get(format!("ISBN:{isbn13}"))?;
    let title = json_string(data, "title")?;

    let authors: Vec<String> = data
        .get("authors")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|author| json_string(author, "name"))
                .collect()
        })
        .unwrap_or_default();

    // Open Library 存在无作者的脏数据/推广条目；缺少作者时视为不可用，
    // 继续回退到下一个 Provider，避免把垃圾记录录入馆藏。
    if authors.is_empty() {
        return None;
    }

    let publisher = data
        .get("publishers")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|publisher| json_string(publisher, "name"));

    let published_year = json_string(data, "publish_date").and_then(|raw| parse_year(&raw));
    let pages = data.get("number_of_pages").and_then(parse_pages);
    let summary = json_string(data, "notes").map(|text| truncate_summary(&text));
    let cover_url = data
        .get("cover")
        .and_then(|cover| {
            json_string(cover, "medium")
                .or_else(|| json_string(cover, "large"))
                .or_else(|| json_string(cover, "small"))
        })
        .and_then(|url| normalize_cover_url(&url));

    let mut book = BookMetadata::new(isbn13, title, "open_library");
    book.authors = authors;
    book.publisher = publisher;
    book.published_year = published_year;
    book.pages = pages;
    book.summary = summary;
    book.cover_url = cover_url;
    Some(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_library_payload() {
        let payload: Value = serde_json::from_str(
            r#"{
              "ISBN:9780132350884": {
                "title": "Clean Code",
                "authors": [{"name": "Robert C. Martin"}],
                "publishers": [{"name": "Prentice Hall"}],
                "publish_date": "2008",
                "number_of_pages": 464,
                "cover": {"medium": "https://covers.openlibrary.org/b/id/1-M.jpg"}
              }
            }"#,
        )
        .unwrap();

        let book = parse_open_library(&payload, "9780132350884").unwrap();
        assert_eq!(book.title, "Clean Code");
        assert_eq!(book.authors, vec!["Robert C. Martin"]);
        assert_eq!(book.published_year, Some(2008));
        assert!(book.cover_url.is_some());
    }

    #[test]
    fn returns_none_for_empty_payload() {
        let payload: Value = serde_json::json!({});
        assert!(parse_open_library(&payload, "9780132350884").is_none());
    }

    #[test]
    fn rejects_records_without_authors() {
        let payload: Value = serde_json::json!({
            "ISBN:9780132350884": {
                "title": "Earn2Trade Discount Code",
                "publishers": [{"name": "Promo"}],
                "publish_date": "2026"
            }
        });
        assert!(parse_open_library(&payload, "9780132350884").is_none());
    }
}
