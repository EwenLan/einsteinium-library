use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::BookMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookStatus {
    Active,
    Withdrawn,
}

impl BookStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Withdrawn => "withdrawn",
        }
    }
}

impl FromStr for BookStatus {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "active" => Ok(Self::Active),
            "withdrawn" => Ok(Self::Withdrawn),
            _ => Err(()),
        }
    }
}

impl fmt::Display for BookStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 已录入馆藏的书目记录。`created_at` 为 RFC 3339 UTC 文本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub id: String,
    pub isbn13: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub tags: Vec<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i32>,
    pub pages: Option<i32>,
    pub price: Option<String>,
    pub summary: Option<String>,
    pub cover_url: Option<String>,
    pub source: String,
    pub status: BookStatus,
    pub total_copies: i64,
    pub borrowed_copies: i64,
    pub available_copies: i64,
    pub reserved_copies: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl Book {
    pub fn from_metadata(id: String, metadata: BookMetadata, created_at: String) -> Self {
        Self {
            id,
            isbn13: metadata.isbn13,
            title: metadata.title,
            subtitle: metadata.subtitle,
            authors: metadata.authors,
            tags: Vec::new(),
            publisher: metadata.publisher,
            published_year: metadata.published_year,
            pages: metadata.pages,
            price: metadata.price,
            summary: metadata.summary,
            cover_url: metadata.cover_url,
            source: metadata.source,
            status: BookStatus::Active,
            total_copies: 1,
            borrowed_copies: 0,
            available_copies: 1,
            reserved_copies: 0,
            updated_at: created_at.clone(),
            created_at,
        }
    }

    /// 当前是否可借（供状态展示；实际借出仍有数据库触发器兜底）。
    pub const fn is_available(&self) -> bool {
        matches!(self.status, BookStatus::Active) && self.available_copies > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BookMetadata;

    #[test]
    fn new_book_starts_with_one_available_copy() {
        let book = Book::from_metadata(
            "id".into(),
            BookMetadata::new("9780132350884", "Clean Code", "test"),
            "2026-12-09T00:00:00Z".into(),
        );
        assert_eq!(book.total_copies, 1);
        assert_eq!(book.available_copies, 1);
        assert_eq!(book.borrowed_copies, 0);
        assert_eq!(book.reserved_copies, 0);
        assert!(book.is_available());
        assert_eq!(book.status, BookStatus::Active);
    }
}
