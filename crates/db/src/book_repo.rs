use async_trait::async_trait;
use elib_app::{BookRepository, RepositoryError};
use elib_domain::{Book, BookStatus};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;

use crate::Database;

#[derive(Clone)]
pub struct SqliteBookRepository {
    db: Database,
}

impl SqliteBookRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

async fn fetch_search_rows(
    pool: &SqlitePool,
    pattern: &str,
    tag_filter: &str,
    limit: u32,
) -> Result<Vec<SqliteRow>, RepositoryError> {
    sqlx::query(
        r#"
            SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                   pages, price, summary, cover_url, source, status,
                   total_copies, borrowed_copies, available_copies, reserved_copies,
                   created_at, updated_at,
                   COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                             WHERE book_id = books.id), '') AS tags
            FROM books
            WHERE status = 'active'
              AND (
                title LIKE ? ESCAPE '\'
                OR authors_json LIKE ? ESCAPE '\'
                OR isbn13 LIKE ? ESCAPE '\'
                OR publisher LIKE ? ESCAPE '\'
                OR EXISTS (
                    SELECT 1 FROM book_tags bt
                    WHERE bt.book_id = books.id AND bt.tag LIKE ? ESCAPE '\'
                )
              )
              AND (
                ? = ''
                OR EXISTS (
                    SELECT 1 FROM book_tags bt
                    WHERE bt.book_id = books.id AND bt.tag = ?
                )
              )
            ORDER BY created_at DESC
            LIMIT ?
            "#,
    )
    .bind(pattern)
    .bind(pattern)
    .bind(pattern)
    .bind(pattern)
    .bind(pattern)
    .bind(tag_filter)
    .bind(tag_filter)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(db_error)
}

#[async_trait]
impl BookRepository for SqliteBookRepository {
    async fn find_by_isbn(&self, isbn13: &str) -> Result<Option<Book>, RepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                   pages, price, summary, cover_url, source, status,
                   total_copies, borrowed_copies, available_copies, reserved_copies,
                   created_at, updated_at,
                   COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                             WHERE book_id = books.id), '') AS tags
            FROM books
            WHERE isbn13 = ?
            "#,
        )
        .bind(isbn13)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        row.as_ref().map(row_to_book).transpose()
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<Book>, RepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                   pages, price, summary, cover_url, source, status,
                   total_copies, borrowed_copies, available_copies, reserved_copies,
                   created_at, updated_at,
                   COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                             WHERE book_id = books.id), '') AS tags
            FROM books
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        row.as_ref().map(row_to_book).transpose()
    }

    async fn insert(&self, book: &Book) -> Result<(), RepositoryError> {
        let book = book.clone();
        self.db
            .write_transaction::<(), RepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let authors_json = serde_json::to_string(&book.authors)
                        .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    let result = sqlx::query(
                        r#"
                        INSERT INTO books (
                            id, isbn13, title, subtitle, authors_json, publisher, published_year,
                            pages, price, summary, cover_url, source, created_at, updated_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                        "#,
                    )
                    .bind(&book.id)
                    .bind(&book.isbn13)
                    .bind(&book.title)
                    .bind(&book.subtitle)
                    .bind(authors_json)
                    .bind(&book.publisher)
                    .bind(book.published_year)
                    .bind(book.pages)
                    .bind(&book.price)
                    .bind(&book.summary)
                    .bind(&book.cover_url)
                    .bind(&book.source)
                    .bind(&book.created_at)
                    .bind(&book.created_at)
                    .execute(&mut *tx)
                    .await;
                    match result {
                        Ok(_) => {
                            insert_item(tx, &book.id, &book.created_at).await?;
                            Ok(())
                        }
                        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
                            Err(RepositoryError::Conflict)
                        }
                        Err(error) => Err(RepositoryError::Database(error.to_string())),
                    }
                })
            })
            .await
    }

    async fn list_recent(&self, limit: u32) -> Result<Vec<Book>, RepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                   pages, price, summary, cover_url, source, status,
                   total_copies, borrowed_copies, available_copies, reserved_copies,
                   created_at, updated_at,
                   COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                             WHERE book_id = books.id), '') AS tags
            FROM books
            WHERE status = 'active'
            ORDER BY created_at DESC
            LIMIT ?
            "#,
        )
        .bind(i64::from(limit))
        .fetch_all(self.db.pool())
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        rows.iter().map(row_to_book).collect()
    }

    async fn search(
        &self,
        query: &str,
        tag: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Book>, RepositoryError> {
        let pattern = search_pattern(query);
        let tag_filter = tag.unwrap_or("");
        let rows = fetch_search_rows(self.db.pool(), &pattern, tag_filter, limit).await?;
        rows.iter().map(row_to_book).collect()
    }

    async fn list_all(&self) -> Result<Vec<Book>, RepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                   pages, price, summary, cover_url, source, status,
                   total_copies, borrowed_copies, available_copies, reserved_copies,
                   created_at, updated_at,
                   COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                             WHERE book_id = books.id), '') AS tags
            FROM books
            WHERE status = 'active'
            ORDER BY created_at DESC
            "#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        rows.iter().map(row_to_book).collect()
    }

    async fn list_tags(&self) -> Result<Vec<String>, RepositoryError> {
        let rows = sqlx::query("SELECT DISTINCT tag FROM book_tags ORDER BY tag ASC")
            .fetch_all(self.db.pool())
            .await
            .map_err(|error| RepositoryError::Database(error.to_string()))?;

        rows.iter()
            .map(|row| {
                row.try_get::<String, _>("tag")
                    .map_err(|error| RepositoryError::Database(error.to_string()))
            })
            .collect()
    }

    async fn update_metadata(&self, book: &Book) -> Result<(), RepositoryError> {
        let book = book.clone();
        self.db
            .write_transaction::<(), RepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let authors_json = serde_json::to_string(&book.authors)
                        .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    let result = sqlx::query(
                        r#"
                        UPDATE books
                        SET title = ?, subtitle = ?, authors_json = ?, publisher = ?,
                            published_year = ?, pages = ?, price = ?, summary = ?, updated_at = ?
                        WHERE id = ?
                        "#,
                    )
                    .bind(&book.title)
                    .bind(&book.subtitle)
                    .bind(authors_json)
                    .bind(&book.publisher)
                    .bind(book.published_year)
                    .bind(book.pages)
                    .bind(&book.price)
                    .bind(&book.summary)
                    .bind(&book.updated_at)
                    .bind(&book.id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(RepositoryError::NotFound);
                    }
                    sqlx::query("DELETE FROM book_tags WHERE book_id = ?")
                        .bind(&book.id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    for tag in &book.tags {
                        sqlx::query("INSERT OR IGNORE INTO book_tags (book_id, tag) VALUES (?, ?)")
                            .bind(&book.id)
                            .bind(tag)
                            .execute(&mut *tx)
                            .await
                            .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn add_copy(&self, id: &str, updated_at: &str) -> Result<Book, RepositoryError> {
        let id = id.to_string();
        let updated_at = updated_at.to_string();
        self.db
            .write_transaction::<Book, RepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        UPDATE books
                        SET status = 'active',
                            total_copies = CASE WHEN status = 'withdrawn' THEN 1 ELSE total_copies + 1 END,
                            available_copies = CASE WHEN status = 'withdrawn' THEN 1 ELSE available_copies + 1 END,
                            updated_at = ?
                        WHERE id = ?
                        "#,
                    )
                    .bind(&updated_at)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(RepositoryError::NotFound);
                    }
                    insert_item(tx, &id, &updated_at).await?;
                    let row = sqlx::query(
                        r#"
                        SELECT id, isbn13, title, subtitle, authors_json, publisher, published_year,
                               pages, price, summary, cover_url, source, status,
                               total_copies, borrowed_copies, available_copies, reserved_copies,
                               created_at, updated_at,
                               COALESCE((SELECT GROUP_CONCAT(tag, char(31)) FROM book_tags
                                         WHERE book_id = books.id), '') AS tags
                        FROM books
                        WHERE id = ?
                        "#,
                    )
                    .bind(&id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    row.as_ref()
                        .map(row_to_book)
                        .transpose()?
                        .ok_or(RepositoryError::NotFound)
                })
            })
            .await
    }

    async fn remove_copy(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError> {
        let id = id.to_string();
        let updated_at = updated_at.to_string();
        self.db
            .write_transaction::<bool, RepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let item_id: Option<String> = sqlx::query_scalar(
                        r#"
                        SELECT id FROM items
                        WHERE book_id = ? AND status = 'available'
                        ORDER BY created_at ASC, id ASC
                        LIMIT 1
                        "#,
                    )
                    .bind(&id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    let Some(item_id) = item_id else {
                        return Ok(false);
                    };
                    let result = sqlx::query(
                        r#"
                        UPDATE books
                        SET total_copies = total_copies - 1,
                            available_copies = available_copies - 1,
                            updated_at = ?
                        WHERE id = ?
                          AND status = 'active'
                          AND total_copies > 1
                          AND available_copies > 0
                        "#,
                    )
                    .bind(&updated_at)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Ok(false);
                    }
                    sqlx::query(
                        "UPDATE items SET status = 'withdrawn', updated_at = ? WHERE id = ?",
                    )
                    .bind(&updated_at)
                    .bind(&item_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    Ok(true)
                })
            })
            .await
    }

    async fn withdraw(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError> {
        let id = id.to_string();
        let updated_at = updated_at.to_string();
        self.db
            .write_transaction::<bool, RepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        UPDATE books
                        SET status = 'withdrawn',
                            total_copies = 0,
                            available_copies = 0,
                            updated_at = ?
                        WHERE id = ?
                          AND status = 'active'
                          AND borrowed_copies = 0
                          AND reserved_copies = 0
                        "#,
                    )
                    .bind(&updated_at)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 1 {
                        sqlx::query(
                            "UPDATE items SET status = 'withdrawn', updated_at = ? \
                             WHERE book_id = ? AND status = 'available'",
                        )
                        .bind(&updated_at)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| RepositoryError::Database(error.to_string()))?;
                    }
                    Ok(result.rows_affected() == 1)
                })
            })
            .await
    }
}

async fn insert_item(
    tx: &mut SqliteConnection,
    book_id: &str,
    timestamp: &str,
) -> Result<(), RepositoryError> {
    sqlx::query(
        "INSERT INTO items (id, book_id, item_code, status, created_at, updated_at) \
         VALUES (?, ?, NULL, 'available', ?, ?)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(book_id)
    .bind(timestamp)
    .bind(timestamp)
    .execute(&mut *tx)
    .await
    .map_err(|error| RepositoryError::Database(error.to_string()))?;
    Ok(())
}

fn search_pattern(query: &str) -> String {
    format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"))
}

fn row_to_book(row: &SqliteRow) -> Result<Book, RepositoryError> {
    macro_rules! column {
        ($name:literal) => {
            row.try_get($name).map_err(db_error)?
        };
    }
    let authors_json: String = column!("authors_json");
    let authors = serde_json::from_str(&authors_json)
        .map_err(|error| RepositoryError::Database(format!("authors_json 解析失败: {error}")))?;
    let raw_status: String = column!("status");
    let status = raw_status
        .parse::<BookStatus>()
        .map_err(|_| RepositoryError::Database(format!("未知书目状态: {raw_status}")))?;
    let raw_tags: String = column!("tags");
    let tags = raw_tags
        .split('\u{1f}')
        .filter(|tag| !tag.is_empty())
        .map(str::to_string)
        .collect();
    Ok(Book {
        id: column!("id"),
        isbn13: column!("isbn13"),
        title: column!("title"),
        subtitle: column!("subtitle"),
        authors,
        publisher: column!("publisher"),
        published_year: column!("published_year"),
        pages: column!("pages"),
        price: column!("price"),
        summary: column!("summary"),
        cover_url: column!("cover_url"),
        source: column!("source"),
        status,
        total_copies: column!("total_copies"),
        borrowed_copies: column!("borrowed_copies"),
        available_copies: column!("available_copies"),
        reserved_copies: column!("reserved_copies"),
        created_at: column!("created_at"),
        updated_at: column!("updated_at"),
        tags,
    })
}

fn db_error(error: sqlx::Error) -> RepositoryError {
    RepositoryError::Database(error.to_string())
}
