use crate::Database;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_app::{CacheError, CachedMetadata, MetadataCache};
use elib_domain::BookMetadata;

#[derive(Clone)]
pub struct SqliteMetadataCache {
    db: Database,
}

impl SqliteMetadataCache {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

#[async_trait]
impl MetadataCache for SqliteMetadataCache {
    async fn get(&self, isbn13: &str) -> Result<Option<CachedMetadata>, CacheError> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT payload_json, fetched_at FROM metadata_cache WHERE isbn13 = ?")
                .bind(isbn13)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|error| CacheError::Read(error.to_string()))?;

        let Some((payload, fetched_at)) = row else {
            return Ok(None);
        };

        let book: BookMetadata =
            serde_json::from_str(&payload).map_err(|error| CacheError::Read(error.to_string()))?;
        let fetched_at = DateTime::parse_from_rfc3339(&fetched_at)
            .map_err(|error| CacheError::Read(error.to_string()))?
            .with_timezone(&Utc);

        Ok(Some(CachedMetadata { book, fetched_at }))
    }

    async fn put(&self, book: &BookMetadata, fetched_at: DateTime<Utc>) -> Result<(), CacheError> {
        let payload =
            serde_json::to_string(book).map_err(|error| CacheError::Write(error.to_string()))?;
        let isbn = book.isbn13.clone();
        let source = book.source.clone();
        self.db
            .write_transaction::<(), CacheError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query(
                        r#"
                        INSERT INTO metadata_cache (isbn13, payload_json, source, fetched_at)
                        VALUES (?, ?, ?, ?)
                        ON CONFLICT(isbn13) DO UPDATE SET
                            payload_json = excluded.payload_json,
                            source = excluded.source,
                            fetched_at = excluded.fetched_at
                        "#,
                    )
                    .bind(isbn)
                    .bind(payload)
                    .bind(source)
                    .bind(fetched_at.to_rfc3339())
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| CacheError::Write(error.to_string()))?;
                    Ok(())
                })
            })
            .await
    }
}
