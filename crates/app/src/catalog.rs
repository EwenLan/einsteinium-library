use std::sync::Arc;

use async_trait::async_trait;
use elib_domain::{Book, BookMetadata, DomainError, normalize_isbn};
use thiserror::Error;
use uuid::Uuid;

use crate::{Clock, MetadataService, ServiceError};

#[async_trait]
pub trait BookRepository: Send + Sync {
    async fn find_by_isbn(&self, isbn13: &str) -> Result<Option<Book>, RepositoryError>;
    async fn find_by_id(&self, id: &str) -> Result<Option<Book>, RepositoryError>;
    async fn insert(&self, book: &Book) -> Result<(), RepositoryError>;
    async fn list_recent(&self, limit: u32) -> Result<Vec<Book>, RepositoryError>;
    async fn search(
        &self,
        query: &str,
        tag: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Book>, RepositoryError>;
    async fn list_all(&self) -> Result<Vec<Book>, RepositoryError>;
    async fn list_tags(&self) -> Result<Vec<String>, RepositoryError>;
    async fn update_metadata(&self, book: &Book) -> Result<(), RepositoryError>;
    /// 增加一册馆藏；若书目已下架，则恢复为 1 册。
    async fn add_copy(&self, id: &str, updated_at: &str) -> Result<Book, RepositoryError>;
    /// 减少一册可借馆藏；只剩 1 册、无可用册或已下架时返回 false。
    async fn remove_copy(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError>;
    /// 下架书目；有在借或保留时返回 false，由调用方报冲突。
    async fn withdraw(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError>;
}

#[derive(Debug, Error)]
pub enum RepositoryError {
    #[error("数据库错误: {0}")]
    Database(String),
    #[error("同一 ISBN 已存在")]
    Conflict,
    #[error("书目不存在")]
    NotFound,
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("ISBN 无效: {0}")]
    InvalidIsbn(#[from] DomainError),
    #[error("书目查询失败: {0}")]
    Metadata(#[from] ServiceError),
    #[error("书目不存在")]
    NotFound,
    #[error("书目还有在借或保留，不能下架")]
    InUse,
    #[error("至少保留一册馆藏；如需移除全部请下架书目")]
    LastCopy,
    #[error("没有可减少的可借馆藏")]
    NoAvailableCopy,
    #[error("书目信息不合法: {0}")]
    Validation(String),
    #[error("书目保存失败: {0}")]
    Repository(#[from] RepositoryError),
}

#[derive(Debug, Clone, Default)]
pub struct BookUpdate {
    pub title: Option<String>,
    pub subtitle: Option<Option<String>>,
    pub authors: Option<Vec<String>>,
    pub publisher: Option<Option<String>>,
    pub published_year: Option<Option<i32>>,
    pub pages: Option<Option<i32>>,
    pub price: Option<Option<String>>,
    pub summary: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub enum CreateOutcome {
    Created(Book),
    Existing(Book),
}

impl CreateOutcome {
    pub fn book(&self) -> &Book {
        match self {
            Self::Created(book) | Self::Existing(book) => book,
        }
    }

    pub fn created(&self) -> bool {
        matches!(self, Self::Created(_))
    }
}

pub struct CatalogService {
    metadata: Arc<MetadataService>,
    repository: Arc<dyn BookRepository>,
    clock: Arc<dyn Clock>,
}

impl CatalogService {
    pub fn new(
        metadata: Arc<MetadataService>,
        repository: Arc<dyn BookRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            metadata,
            repository,
            clock,
        }
    }

    /// 扫码/手输 ISBN 后录入书目：已存在则直接返回，不覆盖已有记录。
    pub async fn create_from_isbn(&self, raw_isbn: &str) -> Result<CreateOutcome, CatalogError> {
        let isbn13 = normalize_isbn(raw_isbn)?;

        if let Some(existing) = self.repository.find_by_isbn(&isbn13).await? {
            return Ok(CreateOutcome::Existing(existing));
        }

        let lookup = self.metadata.lookup(&isbn13).await?;
        let book = Book::from_metadata(
            Uuid::now_v7().to_string(),
            lookup.book,
            self.clock.now().to_rfc3339(),
        );

        match self.repository.insert(&book).await {
            Ok(()) => Ok(CreateOutcome::Created(book)),
            Err(RepositoryError::Conflict) => {
                // 并发录入同一 ISBN：回读已存在记录，返回幂等结果。
                let existing = self
                    .repository
                    .find_by_isbn(&isbn13)
                    .await?
                    .ok_or(CatalogError::Repository(RepositoryError::Conflict))?;
                Ok(CreateOutcome::Existing(existing))
            }
            Err(error) => Err(CatalogError::Repository(error)),
        }
    }

    pub async fn list_recent(&self, limit: u32) -> Result<Vec<Book>, CatalogError> {
        self.repository
            .list_recent(limit)
            .await
            .map_err(CatalogError::Repository)
    }

    pub async fn search(
        &self,
        query: &str,
        tag: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Book>, CatalogError> {
        self.repository
            .search(
                query.trim(),
                tag.map(str::trim).filter(|tag| !tag.is_empty()),
                limit,
            )
            .await
            .map_err(CatalogError::Repository)
    }

    pub async fn find_by_id(&self, book_id: &str) -> Result<Option<Book>, CatalogError> {
        self.repository
            .find_by_id(book_id)
            .await
            .map_err(CatalogError::Repository)
    }

    pub async fn list_all(&self) -> Result<Vec<Book>, CatalogError> {
        self.repository
            .list_all()
            .await
            .map_err(CatalogError::Repository)
    }

    pub async fn list_tags(&self) -> Result<Vec<String>, CatalogError> {
        self.repository
            .list_tags()
            .await
            .map_err(CatalogError::Repository)
    }

    /// 图书馆员编辑书目元数据；馆藏计数/借阅状态不受影响。
    pub async fn update_book(
        &self,
        book_id: &str,
        input: BookUpdate,
    ) -> Result<Book, CatalogError> {
        let Some(mut book) = self.repository.find_by_id(book_id).await? else {
            return Err(CatalogError::NotFound);
        };
        apply_update(&mut book, input)?;
        book.updated_at = self.clock.now().to_rfc3339();
        self.repository.update_metadata(&book).await?;
        Ok(book)
    }

    /// 采编：为已有书目增加一册；已下架书目会恢复为 1 册。
    pub async fn add_copy(&self, book_id: &str) -> Result<Book, CatalogError> {
        self.repository
            .add_copy(book_id, &self.clock.now().to_rfc3339())
            .await
            .map_err(|error| match error {
                RepositoryError::NotFound => CatalogError::NotFound,
                other => CatalogError::Repository(other),
            })
    }

    /// 采编：减少一册可借馆藏；借出/保留中的册数不能减，最后一册需走“下架”。
    pub async fn remove_copy(&self, book_id: &str) -> Result<Book, CatalogError> {
        let removed = self
            .repository
            .remove_copy(book_id, &self.clock.now().to_rfc3339())
            .await?;
        if removed {
            return self
                .repository
                .find_by_id(book_id)
                .await?
                .ok_or(CatalogError::NotFound);
        }

        let Some(book) = self.repository.find_by_id(book_id).await? else {
            return Err(CatalogError::NotFound);
        };
        if !matches!(book.status, elib_domain::BookStatus::Active) {
            return Err(CatalogError::NotFound);
        }
        if book.available_copies <= 0 {
            return Err(CatalogError::NoAvailableCopy);
        }
        if book.total_copies <= 1 {
            return Err(CatalogError::LastCopy);
        }
        Err(CatalogError::NoAvailableCopy)
    }

    /// 采编：下架书目。存在在借/保留时拒绝，避免馆藏数量失真。
    pub async fn withdraw(&self, book_id: &str) -> Result<(), CatalogError> {
        let withdrawn = self
            .repository
            .withdraw(book_id, &self.clock.now().to_rfc3339())
            .await?;
        if withdrawn {
            return Ok(());
        }
        if self.repository.find_by_id(book_id).await?.is_none() {
            return Err(CatalogError::NotFound);
        }
        Err(CatalogError::InUse)
    }
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut result = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_string();
        if tag.is_empty() || result.contains(&tag) {
            continue;
        }
        result.push(tag);
        if result.len() >= 32 {
            break;
        }
    }
    result
}

/// 测试与本地调试用：允许直接基于已知元数据构造记录。
pub fn book_from_metadata(metadata: BookMetadata, created_at: String) -> Book {
    Book::from_metadata(Uuid::now_v7().to_string(), metadata, created_at)
}

const MAX_TITLE_CHARS: usize = 500;
const MAX_AUTHOR_COUNT: usize = 32;
const MIN_PUBLISHED_YEAR: i32 = 1000;
const MAX_PUBLISHED_YEAR: i32 = 3000;
const MAX_SUMMARY_CHARS: usize = 20_000;

fn apply_update(book: &mut Book, input: BookUpdate) -> Result<(), CatalogError> {
    if let Some(title) = input.title {
        apply_title(book, title)?;
    }
    if let Some(subtitle) = input.subtitle {
        book.subtitle = optional_text(subtitle);
    }
    if let Some(authors) = input.authors {
        book.authors = normalize_authors(authors);
    }
    if let Some(publisher) = input.publisher {
        book.publisher = optional_text(publisher);
    }
    if let Some(year) = input.published_year {
        apply_year(book, year)?;
    }
    if let Some(pages) = input.pages {
        apply_pages(book, pages)?;
    }
    if let Some(price) = input.price {
        book.price = optional_text(price);
    }
    if let Some(summary) = input.summary {
        apply_summary(book, summary)?;
    }
    if let Some(tags) = input.tags {
        book.tags = normalize_tags(tags);
    }
    Ok(())
}

fn apply_title(book: &mut Book, title: String) -> Result<(), CatalogError> {
    let title = title.trim().to_string();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        return Err(CatalogError::Validation(format!(
            "题名不能为空且不超过 {MAX_TITLE_CHARS} 个字符"
        )));
    }
    book.title = title;
    Ok(())
}

fn normalize_authors(authors: Vec<String>) -> Vec<String> {
    authors
        .into_iter()
        .map(|author| author.trim().to_string())
        .filter(|author| !author.is_empty())
        .take(MAX_AUTHOR_COUNT)
        .collect()
}

fn optional_text(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn apply_year(book: &mut Book, year: Option<i32>) -> Result<(), CatalogError> {
    if year.is_some_and(|value| !(MIN_PUBLISHED_YEAR..=MAX_PUBLISHED_YEAR).contains(&value)) {
        return Err(CatalogError::Validation(format!(
            "出版年份应在 {MIN_PUBLISHED_YEAR}–{MAX_PUBLISHED_YEAR} 之间"
        )));
    }
    book.published_year = year;
    Ok(())
}

fn apply_pages(book: &mut Book, pages: Option<i32>) -> Result<(), CatalogError> {
    if pages.is_some_and(|value| value < 0) {
        return Err(CatalogError::Validation("页数不能为负数".into()));
    }
    book.pages = pages;
    Ok(())
}

fn apply_summary(book: &mut Book, summary: Option<String>) -> Result<(), CatalogError> {
    let summary = optional_text(summary);
    if summary
        .as_ref()
        .is_some_and(|value| value.chars().count() > MAX_SUMMARY_CHARS)
    {
        return Err(CatalogError::Validation(format!(
            "简介不能超过 {MAX_SUMMARY_CHARS} 个字符"
        )));
    }
    book.summary = summary;
    Ok(())
}
