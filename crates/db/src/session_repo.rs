use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_app::{AuthRepositoryError, SessionRecord, SessionRepository};
use sqlx::{Row, sqlite::SqliteRow};

use crate::Database;

#[derive(Clone)]
pub struct SqliteSessionRepository {
    db: Database,
}

impl SqliteSessionRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

#[async_trait]
impl SessionRepository for SqliteSessionRepository {
    async fn create(&self, session: &SessionRecord) -> Result<(), AuthRepositoryError> {
        let session = session.clone();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query(
                        r#"
                        INSERT INTO sessions (
                            id, user_id, token_hash, csrf_token, created_at,
                            last_seen_at, expires_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?)
                        "#,
                    )
                    .bind(&session.id)
                    .bind(&session.user_id)
                    .bind(&session.token_hash)
                    .bind(&session.csrf_token)
                    .bind(session.created_at.to_rfc3339())
                    .bind(session.last_seen_at.to_rfc3339())
                    .bind(session.expires_at.to_rfc3339())
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    Ok(())
                })
            })
            .await
    }

    async fn find_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<SessionRecord>, AuthRepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, user_id, token_hash, csrf_token, created_at, last_seen_at, expires_at
            FROM sessions
            WHERE token_hash = ?
            "#,
        )
        .bind(token_hash)
        .fetch_optional(self.db.pool())
        .await
        .map_err(db_error)?;

        row.as_ref().map(row_to_session).transpose()
    }

    async fn delete(&self, id: &str) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query("DELETE FROM sessions WHERE id = ?")
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    Ok(())
                })
            })
            .await
    }

    async fn delete_by_user(&self, user_id: &str) -> Result<(), AuthRepositoryError> {
        let user_id = user_id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query("DELETE FROM sessions WHERE user_id = ?")
                        .bind(&user_id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    Ok(())
                })
            })
            .await
    }

    async fn touch(&self, id: &str, at: DateTime<Utc>) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query("UPDATE sessions SET last_seen_at = ? WHERE id = ?")
                        .bind(at.to_rfc3339())
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    Ok(())
                })
            })
            .await
    }
}

fn row_to_session(row: &SqliteRow) -> Result<SessionRecord, AuthRepositoryError> {
    Ok(SessionRecord {
        id: row.try_get("id").map_err(db_error)?,
        user_id: row.try_get("user_id").map_err(db_error)?,
        token_hash: row.try_get("token_hash").map_err(db_error)?,
        csrf_token: row.try_get("csrf_token").map_err(db_error)?,
        created_at: parse_time(row, "created_at")?,
        last_seen_at: parse_time(row, "last_seen_at")?,
        expires_at: parse_time(row, "expires_at")?,
    })
}

fn parse_time(row: &SqliteRow, column: &str) -> Result<DateTime<Utc>, AuthRepositoryError> {
    let raw: String = row.try_get(column).map_err(db_error)?;
    DateTime::parse_from_rfc3339(&raw)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|error| AuthRepositoryError::Database(format!("{column} 时间解析失败: {error}")))
}

fn db_error(error: sqlx::Error) -> AuthRepositoryError {
    AuthRepositoryError::Database(error.to_string())
}
