use serde::{Deserialize, Serialize};

/// 书目元数据。`source` 由具体 Provider 写入，供界面标注数据来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookMetadata {
    pub isbn13: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i32>,
    pub pages: Option<i32>,
    pub price: Option<String>,
    pub summary: Option<String>,
    pub cover_url: Option<String>,
    pub source: String,
}

impl BookMetadata {
    pub fn new(
        isbn13: impl Into<String>,
        title: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            isbn13: isbn13.into(),
            title: title.into(),
            subtitle: None,
            authors: Vec::new(),
            publisher: None,
            published_year: None,
            pages: None,
            price: None,
            summary: None,
            cover_url: None,
            source: source.into(),
        }
    }
}
