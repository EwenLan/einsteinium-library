use async_trait::async_trait;
use elib_app::{MetadataProvider, ProviderError};
use elib_domain::BookMetadata;
use reqwest::{Client, StatusCode};
use serde_json::Value;

use crate::util::{
    json_string, normalize_cover_url, parse_pages, parse_year, string_array, truncate_summary,
};

const API_BASE: &str = "https://www.googleapis.com/books/v1/volumes";

pub struct GoogleBooksProvider {
    client: Client,
    api_key: Option<String>,
}

impl GoogleBooksProvider {
    pub fn new(client: Client, api_key: Option<String>) -> Self {
        Self {
            client,
            api_key: api_key.filter(|key| !key.trim().is_empty()),
        }
    }
}

#[async_trait]
impl MetadataProvider for GoogleBooksProvider {
    fn name(&self) -> &'static str {
        "google_books"
    }

    async fn lookup(&self, isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
        let mut request = self
            .client
            .get(API_BASE)
            .query(&[("q", format!("isbn:{isbn13}"))]);
        if let Some(api_key) = &self.api_key {
            request = request.query(&[("key", api_key)]);
        }
        let response = request
            .send()
            .await
            .map_err(|error| ProviderError::Http(error.to_string()))?;

        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(ProviderError::Upstream(format!(
                "Google Books 返回 HTTP {}",
                response.status()
            )));
        }

        let payload: Value = response
            .json()
            .await
            .map_err(|error| ProviderError::Parse(error.to_string()))?;

        Ok(parse_google_books(&payload, isbn13))
    }
}

pub(crate) fn parse_google_books(payload: &Value, isbn13: &str) -> Option<BookMetadata> {
    let volume = payload
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("volumeInfo"))?;

    let title = json_string(volume, "title")?;
    let subtitle = json_string(volume, "subtitle");
    let authors = string_array(volume, "authors");
    let publisher = json_string(volume, "publisher");
    let published_year = json_string(volume, "publishedDate").and_then(|raw| parse_year(&raw));
    let pages = volume.get("pageCount").and_then(parse_pages);
    let summary = json_string(volume, "description").map(|text| truncate_summary(&text));
    let cover_url = volume
        .get("imageLinks")
        .and_then(|links| links.get("thumbnail"))
        .and_then(Value::as_str)
        .and_then(normalize_cover_url);

    let mut book = BookMetadata::new(isbn13, title, "google_books");
    book.subtitle = subtitle;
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
    fn parses_google_books_payload() {
        let payload: Value = serde_json::from_str(
            r#"{
              "totalItems": 1,
              "items": [{
                "volumeInfo": {
                  "title": "Clean Code",
                  "subtitle": "A Handbook of Agile Software Craftsmanship",
                  "authors": ["Robert C. Martin"],
                  "publisher": "Prentice Hall",
                  "publishedDate": "2008-08-11",
                  "pageCount": 464,
                  "description": "Even bad code can function.",
                  "imageLinks": {"thumbnail": "http://books.google.com/books/content?id=x"}
                }
              }]
            }"#,
        )
        .unwrap();

        let book = parse_google_books(&payload, "9780132350884").unwrap();
        assert_eq!(book.title, "Clean Code");
        assert_eq!(book.authors, vec!["Robert C. Martin"]);
        assert_eq!(book.published_year, Some(2008));
        assert_eq!(book.pages, Some(464));
        assert!(
            book.cover_url
                .as_deref()
                .unwrap()
                .starts_with("https://books.google.com")
        );
    }

    #[test]
    fn returns_none_when_items_empty() {
        let payload: Value = serde_json::json!({"totalItems": 0, "items": []});
        assert!(parse_google_books(&payload, "9780132350884").is_none());
    }
}
