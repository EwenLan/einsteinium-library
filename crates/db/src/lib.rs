//! SQLite 访问模块：唯一打开数据库、执行迁移、持有连接池的地方。
//!
//! 其他 crate 只能通过本模块的异步 Repository trait 或 `Database` 句柄访问数据库，
//! 不再各自创建 `SqlitePool`。Repository 实现也集中在这里，保证 SQL 不散落到 API/server。

mod actor;
mod book_repo;
mod immediate_commands;
mod immediate_support;
mod loan_repo;
mod reservation_repo;
mod session_repo;
mod sqlite_cache;
mod user_repo;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use chrono::Utc;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

use elib_app::{
    AuthRepositoryError, CacheError, LoanRepositoryError, RepositoryError,
    ReservationRepositoryError,
};
use thiserror::Error;

pub use actor::WritePriority;
pub use book_repo::SqliteBookRepository;
pub use immediate_commands::SqliteImmediateCommands;
pub use loan_repo::SqliteLoanRepository;
pub use reservation_repo::SqliteReservationRepository;
pub use session_repo::SqliteSessionRepository;
pub use sqlite_cache::SqliteMetadataCache;
pub use user_repo::SqliteUserRepository;

/// 闭包事务的 boxed future；由 `Database::write_transaction` 使用。
pub type DbFuture<'a, T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;

/// 数据库打开参数。
#[derive(Debug, Clone)]
pub struct DatabaseOptions {
    pub path: PathBuf,
    pub max_connections: u32,
    pub busy_timeout: Duration,
}

impl DatabaseOptions {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            max_connections: 5,
            busy_timeout: Duration::from_secs(5),
        }
    }

    pub fn max_connections(mut self, value: u32) -> Self {
        self.max_connections = value;
        self
    }

    pub fn busy_timeout(mut self, value: Duration) -> Self {
        self.busy_timeout = value;
        self
    }
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("创建数据库目录失败: {0}")]
    Directory(#[from] std::io::Error),
    #[error("连接 SQLite 失败: {0}")]
    Connect(#[from] sqlx::Error),
    #[error("执行数据库迁移失败: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("数据库事务失败: {0}")]
    Transaction(String),
}

/// 进程内唯一的 SQLite 入口。
#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
    actor: actor::DbActor,
}

impl Database {
    /// 打开数据库并执行所有迁移。调用方不再直接持有 `SqlitePool`。
    pub async fn open(options: DatabaseOptions) -> Result<Self, DbError> {
        if let Some(parent) = options.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connect_options = SqliteConnectOptions::new()
            .filename(&options.path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .busy_timeout(options.busy_timeout);
        let pool = SqlitePoolOptions::new()
            .max_connections(options.max_connections)
            .connect_with(connect_options)
            .await?;
        sqlx::migrate!("../../migrations").run(&pool).await?;
        let actor = actor::DbActor::spawn(pool.clone());
        Ok(Self { pool, actor })
    }

    /// 仅供本模块的 Repository 实现使用；其他 crate 不能拿到连接池。
    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// 清理过期的 command_idempotency 记录；返回删除行数。
    pub async fn cleanup_expired_idempotency(&self) -> Result<u64, DbError> {
        let now = Utc::now().to_rfc3339();
        self.write_transaction::<u64, DbError, _>(move |tx| {
            Box::pin(async move {
                let result = sqlx::query("DELETE FROM command_idempotency WHERE expires_at < ?")
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| DbError::Transaction(error.to_string()))?;
                Ok(result.rows_affected())
            })
        })
        .await
    }

    /// 在唯一写事务里执行闭包；事务句柄不能逃逸出闭包。
    pub async fn write_transaction<T, E, F>(&self, operation: F) -> Result<T, E>
    where
        F: for<'a> FnOnce(&'a mut sqlx::SqliteConnection) -> DbFuture<'a, T, E> + Send + 'static,
        T: Send + 'static,
        E: Send + 'static + From<DbError>,
    {
        self.write_transaction_with_priority(WritePriority::Durable, operation)
            .await
    }

    /// 带优先级的写事务；Immediate 命令必须使用 Immediate。
    pub async fn write_transaction_with_priority<T, E, F>(
        &self,
        priority: WritePriority,
        operation: F,
    ) -> Result<T, E>
    where
        F: for<'a> FnOnce(&'a mut sqlx::SqliteConnection) -> DbFuture<'a, T, E> + Send + 'static,
        T: Send + 'static,
        E: Send + 'static + From<DbError>,
    {
        self.actor.execute(priority, operation).await
    }
}

impl From<DbError> for RepositoryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<DbError> for LoanRepositoryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<DbError> for ReservationRepositoryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<DbError> for AuthRepositoryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<DbError> for CacheError {
    fn from(error: DbError) -> Self {
        Self::Write(error.to_string())
    }
}

#[async_trait::async_trait]
impl elib_jobs::Readiness for Database {
    async fn check(&self) -> Result<(), String> {
        sqlx::query_scalar::<_, i64>("SELECT 1")
            .fetch_one(self.pool())
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod immediate_commands_tests;
#[cfg(test)]
mod item_tests;
