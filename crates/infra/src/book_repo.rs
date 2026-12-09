use async_trait::async_trait;
use elib_app::{BookRepository, RepositoryError};
use elib_domain::{Book, BookStatus};
use sqlx::{Row, SqlitePool, sqlite::SqliteRow};

#[derive(Clone)]
pub struct SqliteBookRepository {
    pool: SqlitePool,
}

impl SqliteBookRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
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
        .fetch_optional(&self.pool)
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
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        row.as_ref().map(row_to_book).transpose()
    }

    async fn insert(&self, book: &Book) -> Result<(), RepositoryError> {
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
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(sqlx::Error::Database(database_error)) if database_error.is_unique_violation() => {
                Err(RepositoryError::Conflict)
            }
            Err(error) => Err(RepositoryError::Database(error.to_string())),
        }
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
        .fetch_all(&self.pool)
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
        let pattern = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
        let tag_filter = tag.unwrap_or("");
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
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(tag_filter)
        .bind(tag_filter)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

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
        .fetch_all(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        rows.iter().map(row_to_book).collect()
    }

    async fn list_tags(&self) -> Result<Vec<String>, RepositoryError> {
        let rows = sqlx::query("SELECT DISTINCT tag FROM book_tags ORDER BY tag ASC")
            .fetch_all(&self.pool)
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
        let authors_json = serde_json::to_string(&book.authors)
            .map_err(|error| RepositoryError::Database(error.to_string()))?;
        let mut tx = self.pool.begin().await.map_err(db_error)?;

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
        .map_err(db_error)?;

        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }

        sqlx::query("DELETE FROM book_tags WHERE book_id = ?")
            .bind(&book.id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        for tag in &book.tags {
            sqlx::query("INSERT OR IGNORE INTO book_tags (book_id, tag) VALUES (?, ?)")
                .bind(&book.id)
                .bind(tag)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
        }

        tx.commit().await.map_err(db_error)?;
        Ok(())
    }

    async fn add_copy(&self, id: &str, updated_at: &str) -> Result<Book, RepositoryError> {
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
        .bind(updated_at)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }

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
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        row.as_ref()
            .map(row_to_book)
            .transpose()?
            .ok_or(RepositoryError::NotFound)
    }

    async fn remove_copy(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError> {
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
        .bind(updated_at)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        Ok(result.rows_affected() == 1)
    }

    async fn withdraw(&self, id: &str, updated_at: &str) -> Result<bool, RepositoryError> {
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
        .bind(updated_at)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|error| RepositoryError::Database(error.to_string()))?;

        Ok(result.rows_affected() == 1)
    }
}

fn row_to_book(row: &SqliteRow) -> Result<Book, RepositoryError> {
    let authors_json: String = row
        .try_get("authors_json")
        .map_err(|error| RepositoryError::Database(error.to_string()))?;
    let authors = serde_json::from_str(&authors_json)
        .map_err(|error| RepositoryError::Database(format!("authors_json 解析失败: {error}")))?;

    Ok(Book {
        id: row
            .try_get("id")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        isbn13: row
            .try_get("isbn13")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        title: row
            .try_get("title")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        subtitle: row
            .try_get("subtitle")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        authors,
        publisher: row
            .try_get("publisher")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        published_year: row
            .try_get("published_year")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        pages: row
            .try_get("pages")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        price: row
            .try_get("price")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        summary: row
            .try_get("summary")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        cover_url: row
            .try_get("cover_url")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        source: row
            .try_get("source")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        status: {
            let raw: String = row
                .try_get("status")
                .map_err(|error| RepositoryError::Database(error.to_string()))?;
            raw.parse::<BookStatus>()
                .map_err(|_| RepositoryError::Database(format!("未知书目状态: {raw}")))?
        },
        total_copies: row
            .try_get("total_copies")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        borrowed_copies: row
            .try_get("borrowed_copies")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        available_copies: row
            .try_get("available_copies")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        reserved_copies: row
            .try_get("reserved_copies")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        created_at: row
            .try_get("created_at")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        updated_at: row
            .try_get("updated_at")
            .map_err(|error| RepositoryError::Database(error.to_string()))?,
        tags: {
            let raw: String = row
                .try_get("tags")
                .map_err(|error| RepositoryError::Database(error.to_string()))?;
            raw.split('\u{1f}')
                .filter(|tag| !tag.is_empty())
                .map(str::to_string)
                .collect()
        },
    })
}

fn db_error(error: sqlx::Error) -> RepositoryError {
    RepositoryError::Database(error.to_string())
}
