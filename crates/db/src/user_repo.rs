use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_app::{AuthRepositoryError, StoredUser, UserRepository};
use elib_domain::{Role, User, UserStatus};
use sqlx::{Row, sqlite::SqliteRow};

use crate::Database;

#[derive(Clone)]
pub struct SqliteUserRepository {
    db: Database,
}

impl SqliteUserRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    async fn load_tags(&self, user_id: &str) -> Result<Vec<Role>, AuthRepositoryError> {
        let rows = sqlx::query("SELECT tag FROM user_tags WHERE user_id = ? ORDER BY tag")
            .bind(user_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(db_error)?;

        let mut tags = Vec::new();
        for row in rows {
            let raw: String = row.try_get("tag").map_err(db_error)?;
            let tag = raw
                .parse::<Role>()
                .map_err(|_| AuthRepositoryError::Database(format!("未知标签: {raw}")))?;
            tags.push(tag);
        }
        Ok(tags)
    }

    async fn hydrate(&self, row: SqliteRow) -> Result<StoredUser, AuthRepositoryError> {
        let id: String = row.try_get("id").map_err(db_error)?;
        let mut tags = self.load_tags(&id).await?;
        if tags.is_empty() {
            let raw: String = row.try_get("role").map_err(db_error)?;
            tags.push(
                raw.parse::<Role>()
                    .map_err(|_| AuthRepositoryError::Database(format!("未知角色: {raw}")))?,
            );
        }
        row_to_stored_user(&row, tags)
    }
}

#[async_trait]
impl UserRepository for SqliteUserRepository {
    async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredUser>, AuthRepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, password_hash, role, status,
                   user_code, created_at, last_login_at
            FROM users
            WHERE username = ? COLLATE NOCASE
            "#,
        )
        .bind(username)
        .fetch_optional(self.db.pool())
        .await
        .map_err(db_error)?;

        match row {
            Some(row) => self.hydrate(row).await.map(Some),
            None => Ok(None),
        }
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<StoredUser>, AuthRepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, username, display_name, password_hash, role, status,
                   user_code, created_at, last_login_at
            FROM users
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(db_error)?;

        match row {
            Some(row) => self.hydrate(row).await.map(Some),
            None => Ok(None),
        }
    }

    async fn list_accounts(&self) -> Result<Vec<User>, AuthRepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, username, display_name, password_hash, role, status,
                   user_code, created_at, last_login_at
            FROM users
            WHERE status = 'active'
            ORDER BY created_at DESC
            "#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(db_error)?;

        let mut users = Vec::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("id").map_err(db_error)?;
            let mut tags = self.load_tags(&id).await?;
            if tags.is_empty() {
                let raw: String = row.try_get("role").map_err(db_error)?;
                tags.push(
                    raw.parse::<Role>()
                        .map_err(|_| AuthRepositoryError::Database(format!("未知角色: {raw}")))?,
                );
            }
            users.push(row_to_stored_user(&row, tags)?.user);
        }
        Ok(users)
    }

    async fn insert(&self, user: &User, password_hash: &str) -> Result<(), AuthRepositoryError> {
        let user = user.clone();
        let password_hash = password_hash.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let primary = user.primary_role_str();
                    let result = sqlx::query(
                        r#"
                        INSERT INTO users (
                            id, username, display_name, password_hash, role, status,
                            user_code, created_at, updated_at, last_login_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                        "#,
                    )
                    .bind(&user.id)
                    .bind(&user.username)
                    .bind(&user.display_name)
                    .bind(&password_hash)
                    .bind(primary)
                    .bind(user.status.as_str())
                    .bind(&user.user_code)
                    .bind(&user.created_at)
                    .bind(&user.created_at)
                    .bind(&user.last_login_at)
                    .execute(&mut *tx)
                    .await;
                    match result {
                        Ok(_) => {}
                        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
                            return Err(AuthRepositoryError::UsernameTaken);
                        }
                        Err(error) => return Err(AuthRepositoryError::Database(error.to_string())),
                    }
                    for tag in &user.tags {
                        sqlx::query("INSERT OR IGNORE INTO user_tags (user_id, tag) VALUES (?, ?)")
                            .bind(&user.id)
                            .bind(tag.as_str())
                            .execute(&mut *tx)
                            .await
                            .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn update_tags(
        &self,
        id: &str,
        tags: &[Role],
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let Some(primary) = tags.first() else {
            return Err(AuthRepositoryError::Database(
                "至少需要一个权限标签".to_string(),
            ));
        };
        let primary = *primary;
        let tags = tags.to_vec();
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result =
                        sqlx::query("UPDATE users SET role = ?, updated_at = ? WHERE id = ?")
                            .bind(primary.as_str())
                            .bind(updated_at.to_rfc3339())
                            .bind(&id)
                            .execute(&mut *tx)
                            .await
                            .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(AuthRepositoryError::NotFound);
                    }
                    sqlx::query("DELETE FROM user_tags WHERE user_id = ?")
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    for tag in &tags {
                        sqlx::query("INSERT OR IGNORE INTO user_tags (user_id, tag) VALUES (?, ?)")
                            .bind(&id)
                            .bind(tag.as_str())
                            .execute(&mut *tx)
                            .await
                            .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn update_display_name(
        &self,
        id: &str,
        display_name: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        let display_name = display_name.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        "UPDATE users SET display_name = ?, updated_at = ? WHERE id = ?",
                    )
                    .bind(display_name)
                    .bind(updated_at.to_rfc3339())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(AuthRepositoryError::NotFound);
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn update_status(
        &self,
        id: &str,
        status: UserStatus,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result =
                        sqlx::query("UPDATE users SET status = ?, updated_at = ? WHERE id = ?")
                            .bind(status.as_str())
                            .bind(updated_at.to_rfc3339())
                            .bind(&id)
                            .execute(&mut *tx)
                            .await
                            .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(AuthRepositoryError::NotFound);
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn update_password(
        &self,
        id: &str,
        password_hash: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        let password_hash = password_hash.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        "UPDATE users SET password_hash = ?, updated_at = ? WHERE id = ?",
                    )
                    .bind(password_hash)
                    .bind(updated_at.to_rfc3339())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(AuthRepositoryError::NotFound);
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn soft_delete(
        &self,
        id: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        "UPDATE users SET status = 'disabled', updated_at = ? WHERE id = ?",
                    )
                    .bind(updated_at.to_rfc3339())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| AuthRepositoryError::Database(error.to_string()))?;
                    if result.rows_affected() == 0 {
                        return Err(AuthRepositoryError::NotFound);
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn touch_last_login(
        &self,
        id: &str,
        at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError> {
        let id = id.to_string();
        self.db
            .write_transaction::<(), AuthRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    sqlx::query("UPDATE users SET last_login_at = ?, updated_at = ? WHERE id = ?")
                        .bind(at.to_rfc3339())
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

fn row_to_stored_user(row: &SqliteRow, tags: Vec<Role>) -> Result<StoredUser, AuthRepositoryError> {
    let status_raw: String = row.try_get("status").map_err(db_error)?;
    let status = status_raw
        .parse::<UserStatus>()
        .map_err(|_| AuthRepositoryError::Database(format!("未知状态: {status_raw}")))?;

    Ok(StoredUser {
        user: User {
            id: row.try_get("id").map_err(db_error)?,
            username: row.try_get("username").map_err(db_error)?,
            display_name: row.try_get("display_name").map_err(db_error)?,
            user_code: row.try_get("user_code").map_err(db_error)?,
            tags,
            status,
            created_at: row.try_get("created_at").map_err(db_error)?,
            last_login_at: row.try_get("last_login_at").map_err(db_error)?,
        },
        password_hash: row.try_get("password_hash").map_err(db_error)?,
    })
}

fn db_error(error: sqlx::Error) -> AuthRepositoryError {
    AuthRepositoryError::Database(error.to_string())
}
