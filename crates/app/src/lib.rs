//! 应用层：编排书目查询、缓存与外部 Provider，不依赖 Web/DB/HTTP 具体实现。

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use elib_domain::{BookMetadata, DomainError, normalize_isbn};
use thiserror::Error;

pub mod auth;
pub mod catalog;
pub mod code;
pub mod commands;
pub mod export;
pub mod loan;
pub mod reservation;

pub use auth::{
    AuthContext, AuthError, AuthRepositoryError, AuthService, BOOTSTRAP_ADMIN_DISPLAY_NAME,
    BOOTSTRAP_ADMIN_PASSWORD, BOOTSTRAP_ADMIN_USERNAME, LoginOutcome, NewAccount,
    PasswordHashError, PasswordHasher, SessionRecord, SessionRepository, StoredUser, UpdateAccount,
    UserRepository,
};
pub use catalog::{
    BookRepository, BookUpdate, CatalogError, CatalogService, CreateOutcome, RepositoryError,
    book_from_metadata,
};
pub use commands::{CommandError, CommandOutcome, ImmediateCommands};
pub use export::{ExportError, books_to_xlsx};
pub use loan::{LoanError, LoanRepository, LoanRepositoryError, LoanService};
pub use reservation::{
    ReservationError, ReservationRepository, ReservationRepositoryError, ReservationService,
};

#[async_trait]
pub trait MetadataProvider: Send + Sync {
    fn name(&self) -> &'static str;
    async fn lookup(&self, isbn13: &str) -> Result<Option<BookMetadata>, ProviderError>;
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("HTTP 请求失败: {0}")]
    Http(String),
    #[error("响应解析失败: {0}")]
    Parse(String),
    #[error("上游返回异常状态: {0}")]
    Upstream(String),
}

#[derive(Debug, Clone)]
pub struct CachedMetadata {
    pub book: BookMetadata,
    pub fetched_at: DateTime<Utc>,
}

#[async_trait]
pub trait MetadataCache: Send + Sync {
    async fn get(&self, isbn13: &str) -> Result<Option<CachedMetadata>, CacheError>;
    async fn put(&self, book: &BookMetadata, fetched_at: DateTime<Utc>) -> Result<(), CacheError>;
}

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("缓存读取失败: {0}")]
    Read(String),
    #[error("缓存写入失败: {0}")]
    Write(String),
}

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Clone)]
pub struct CoverImage {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[async_trait]
pub trait CoverFetcher: Send + Sync {
    async fn fetch(&self, book: &BookMetadata) -> Result<Option<CoverImage>, CoverError>;
}

#[derive(Debug, Error)]
pub enum CoverError {
    #[error("封面 URL 不合法: {0}")]
    InvalidUrl(String),
    #[error("封面下载失败: {0}")]
    Http(String),
    #[error("封面超过大小限制")]
    TooLarge,
}

#[derive(Debug, Clone)]
pub struct LookupOutcome {
    pub book: BookMetadata,
    /// 是否来自缓存（含过期回退）。
    pub cached: bool,
    /// 缓存已过期，但上游全部失败时返回的旧数据。
    pub stale: bool,
}

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("ISBN 无效: {0}")]
    InvalidIsbn(#[from] DomainError),
    #[error("未找到该 ISBN 的书目")]
    NotFound {
        isbn13: String,
        provider_errors: Vec<String>,
    },
    #[error("所有书目源均不可用")]
    ProvidersUnavailable {
        isbn13: String,
        provider_errors: Vec<String>,
    },
    #[error("缓存错误: {0}")]
    Cache(#[from] CacheError),
}

pub struct MetadataService {
    providers: Vec<Arc<dyn MetadataProvider>>,
    cache: Arc<dyn MetadataCache>,
    clock: Arc<dyn Clock>,
    ttl: Duration,
}

impl MetadataService {
    pub fn new(
        providers: Vec<Arc<dyn MetadataProvider>>,
        cache: Arc<dyn MetadataCache>,
        clock: Arc<dyn Clock>,
        ttl: Duration,
    ) -> Self {
        Self {
            providers,
            cache,
            clock,
            ttl,
        }
    }

    pub fn provider_names(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.name()).collect()
    }

    pub async fn lookup(&self, raw_isbn: &str) -> Result<LookupOutcome, ServiceError> {
        let isbn13 = normalize_isbn(raw_isbn)?;
        let now = self.clock.now();
        let cached = self.cache.get(&isbn13).await?;
        if let Some(outcome) = fresh_cache(&cached, now, self.ttl) {
            return Ok(outcome);
        }
        let result = self.query_providers(&isbn13, now).await;
        if let Some(outcome) = result.outcome {
            return Ok(outcome);
        }
        if let Some(cached) = cached
            && !result.responded
        {
            tracing::warn!(isbn = %isbn13, "所有书目源失败，返回过期缓存");
            return Ok(stale_outcome(cached));
        }
        Err(result.error(isbn13))
    }

    async fn query_providers(&self, isbn13: &str, now: DateTime<Utc>) -> ProviderResult {
        let mut result = ProviderResult::default();
        for provider in &self.providers {
            match provider.lookup(isbn13).await {
                Ok(Some(mut book)) => {
                    book.isbn13 = isbn13.to_string();
                    book.source = provider.name().to_string();
                    if let Err(error) = self.cache.put(&book, now).await {
                        tracing::warn!(%error, isbn = %isbn13, "写入书目缓存失败");
                    }
                    result.outcome = Some(LookupOutcome {
                        book,
                        cached: false,
                        stale: false,
                    });
                    return result;
                }
                Ok(None) => result.responded = true,
                Err(error) => {
                    tracing::warn!(
                        provider = provider.name(),
                        isbn = %isbn13,
                        %error,
                        "书目源查询失败，尝试下一个"
                    );
                    result.errors.push(format!("{}: {error}", provider.name()));
                }
            }
        }
        result
    }
}

fn fresh_cache(
    cached: &Option<CachedMetadata>,
    now: DateTime<Utc>,
    ttl: Duration,
) -> Option<LookupOutcome> {
    let cached = cached.as_ref()?;
    if now - cached.fetched_at >= ttl {
        return None;
    }
    Some(LookupOutcome {
        book: cached.book.clone(),
        cached: true,
        stale: false,
    })
}

fn stale_outcome(cached: CachedMetadata) -> LookupOutcome {
    LookupOutcome {
        book: cached.book,
        cached: true,
        stale: true,
    }
}

#[derive(Default)]
struct ProviderResult {
    outcome: Option<LookupOutcome>,
    responded: bool,
    errors: Vec<String>,
}

impl ProviderResult {
    fn error(self, isbn13: String) -> ServiceError {
        if self.responded {
            ServiceError::NotFound {
                isbn13,
                provider_errors: self.errors,
            }
        } else {
            ServiceError::ProvidersUnavailable {
                isbn13,
                provider_errors: self.errors,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use elib_domain::BookMetadata;

    struct FakeProvider {
        name: &'static str,
        result: Option<BookMetadata>,
    }

    #[async_trait]
    impl MetadataProvider for FakeProvider {
        fn name(&self) -> &'static str {
            self.name
        }

        async fn lookup(&self, _isbn13: &str) -> Result<Option<BookMetadata>, ProviderError> {
            Ok(self.result.clone())
        }
    }

    #[derive(Default)]
    struct MemoryCache {
        value: Mutex<Option<CachedMetadata>>,
    }

    #[async_trait]
    impl MetadataCache for MemoryCache {
        async fn get(&self, _isbn13: &str) -> Result<Option<CachedMetadata>, CacheError> {
            Ok(self.value.lock().unwrap().clone())
        }

        async fn put(
            &self,
            book: &BookMetadata,
            fetched_at: DateTime<Utc>,
        ) -> Result<(), CacheError> {
            *self.value.lock().unwrap() = Some(CachedMetadata {
                book: book.clone(),
                fetched_at,
            });
            Ok(())
        }
    }

    struct FixedClock(DateTime<Utc>);

    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    #[tokio::test]
    async fn returns_provider_result_and_caches_it() {
        let book = BookMetadata::new("9780132350884", "Clean Code", "douban");
        let cache = Arc::new(MemoryCache::default());
        let service = MetadataService::new(
            vec![Arc::new(FakeProvider {
                name: "douban",
                result: Some(book.clone()),
            })],
            cache.clone(),
            Arc::new(FixedClock(Utc::now())),
            Duration::days(30),
        );

        let first = service.lookup("978-0-13-235088-4").await.unwrap();
        assert_eq!(first.book.title, "Clean Code");
        assert!(!first.cached);

        let second = service.lookup("9780132350884").await.unwrap();
        assert!(second.cached);
        assert!(!second.stale);
    }

    #[tokio::test]
    async fn rejects_invalid_isbn_before_calling_provider() {
        let cache = Arc::new(MemoryCache::default());
        let service = MetadataService::new(
            vec![Arc::new(FakeProvider {
                name: "douban",
                result: None,
            })],
            cache,
            Arc::new(FixedClock(Utc::now())),
            Duration::days(30),
        );

        let error = service.lookup("9780132350885").await.unwrap_err();
        assert!(matches!(error, ServiceError::InvalidIsbn(_)));
    }
}
