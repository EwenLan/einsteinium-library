use async_trait::async_trait;
use elib_app::{MetadataProvider, ProviderError};
use elib_domain::BookMetadata;
use reqwest::{Client, StatusCode, header};
use serde_json::Value;

use crate::util::{
    first_string_array, json_string, normalize_cover_url, parse_pages, parse_year, string_array,
    truncate_summary,
};

const API_BASE: &str = "https://m.douban.com/rexxar/api/v2/book/isbn";
const REFERER: &str = "https://book.douban.com/";
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
     AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";

/// 豆瓣移动端书目接口。
///
/// 注意：这是未公开的内部接口，只用于本地可行性验证；生产环境必须替换为
/// 有授权、有 SLA 的书目源。见 HANDOFF.md 的已知限制。
pub struct DoubanProvider {
    client: Client,
}

impl DoubanProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl MetadataProvider for DoubanProvider {
    fn name(&self) -> &'static str {
        "douban"
    }

    async fn lookup(&self, isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
        let response = self
            .client
            .get(format!("{API_BASE}/{isbn13}"))
            .header(header::REFERER, REFERER)
            .header(header::USER_AGENT, USER_AGENT)
            .send()
            .await
            .map_err(|error| ProviderError::Http(error.to_string()))?;

        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST
        ) {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(ProviderError::Upstream(format!(
                "豆瓣返回 HTTP {}",
                response.status()
            )));
        }

        let payload: Value = response
            .json()
            .await
            .map_err(|error| ProviderError::Parse(error.to_string()))?;

        Ok(parse_douban(&payload, isbn13))
    }
}

pub(crate) fn parse_douban(payload: &Value, isbn13: &str) -> Option<BookMetadata> {
    let title = json_string(payload, "title")?;

    let subtitle =
        json_string(payload, "book_subtitle").or_else(|| first_string_array(payload, "subtitle"));
    let authors = string_array(payload, "author");
    let publisher = first_string_array(payload, "press");
    let published_year = first_string_array(payload, "pubdate").and_then(|raw| parse_year(&raw));
    let pages =
        first_string_array(payload, "pages").and_then(|raw| parse_pages(&Value::String(raw)));
    let price = first_string_array(payload, "price");
    let summary = json_string(payload, "intro").map(|text| truncate_summary(&text));
    let cover_url = json_string(payload, "cover_url").and_then(|url| normalize_cover_url(&url));

    let mut book = BookMetadata::new(isbn13, title, "douban");
    book.subtitle = subtitle;
    book.authors = authors;
    book.publisher = publisher;
    book.published_year = published_year;
    book.pages = pages;
    book.price = price;
    book.summary = summary;
    book.cover_url = cover_url;
    Some(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_douban_clean_code_payload() {
        let payload: Value = serde_json::from_str(
            r#"{
                "title": "Clean Code",
                "book_subtitle": "A Handbook of Agile Software Craftsmanship",
                "author": ["Robert C. Martin"],
                "press": ["Prentice Hall"],
                "pubdate": ["2008-8-11"],
                "pages": ["464"],
                "price": ["USD 49.99"],
                "intro": "Even bad code can function.",
                "cover_url": "https://img9.doubanio.com/view/subject/l/public/s29624974.jpg"
            }"#,
        )
        .unwrap();

        let book = parse_douban(&payload, "9780132350884").unwrap();
        assert_eq!(book.title, "Clean Code");
        assert_eq!(book.authors, vec!["Robert C. Martin"]);
        assert_eq!(book.publisher.as_deref(), Some("Prentice Hall"));
        assert_eq!(book.published_year, Some(2008));
        assert_eq!(book.pages, Some(464));
        assert_eq!(book.source, "douban");
        assert!(book.cover_url.unwrap().starts_with("https://"));
    }

    #[test]
    fn returns_none_without_title() {
        let payload: Value = serde_json::json!({"msg": "book_not_found", "code": 6000});
        assert!(parse_douban(&payload, "9780132350884").is_none());
    }
}
