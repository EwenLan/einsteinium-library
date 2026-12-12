use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_domain::{Role, User, UserStatus};
use thiserror::Error;

pub struct StoredUser {
    pub user: User,
    pub password_hash: String,
}

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub id: String,
    pub user_id: String,
    pub token_hash: String,
    pub csrf_token: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub user: User,
    pub session_id: String,
    pub csrf_token: String,
}

#[derive(Debug, Clone)]
pub struct LoginOutcome {
    pub context: AuthContext,
    pub token: String,
    pub expires_at: DateTime<Utc>,
}

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredUser>, AuthRepositoryError>;
    async fn find_by_id(&self, id: &str) -> Result<Option<StoredUser>, AuthRepositoryError>;
    async fn list_accounts(&self) -> Result<Vec<User>, AuthRepositoryError>;
    async fn insert(&self, user: &User, password_hash: &str) -> Result<(), AuthRepositoryError>;
    async fn update_tags(
        &self,
        id: &str,
        tags: &[Role],
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
    async fn update_display_name(
        &self,
        id: &str,
        display_name: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
    async fn update_status(
        &self,
        id: &str,
        status: UserStatus,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
    async fn update_password(
        &self,
        id: &str,
        password_hash: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
    async fn soft_delete(
        &self,
        id: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
    async fn touch_last_login(
        &self,
        id: &str,
        at: DateTime<Utc>,
    ) -> Result<(), AuthRepositoryError>;
}

#[async_trait]
pub trait SessionRepository: Send + Sync {
    async fn create(&self, session: &SessionRecord) -> Result<(), AuthRepositoryError>;
    async fn find_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<SessionRecord>, AuthRepositoryError>;
    async fn delete(&self, id: &str) -> Result<(), AuthRepositoryError>;
    async fn delete_by_user(&self, user_id: &str) -> Result<(), AuthRepositoryError>;
    async fn touch(&self, id: &str, at: DateTime<Utc>) -> Result<(), AuthRepositoryError>;
}

pub trait PasswordHasher: Send + Sync {
    fn hash_password(&self, password: &str) -> Result<String, PasswordHashError>;
    fn verify_password(&self, password: &str, password_hash: &str) -> bool;
}

#[derive(Debug, Error)]
pub enum PasswordHashError {
    #[error("密码哈希失败: {0}")]
    Hash(String),
}

#[derive(Debug, Error)]
pub enum AuthRepositoryError {
    #[error("数据库错误: {0}")]
    Database(String),
    #[error("用户名已存在")]
    UsernameTaken,
    #[error("记录不存在")]
    NotFound,
}

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("用户名或密码错误")]
    InvalidCredentials,
    #[error("登录失败次数过多，请稍后再试")]
    TooManyAttempts,
    #[error("未登录或会话已过期")]
    Unauthorized,
    #[error("没有权限执行该操作")]
    Forbidden,
    #[error("参数不合法: {0}")]
    Validation(String),
    #[error("用户名已存在")]
    UsernameTaken,
    #[error("用户不存在")]
    NotFound,
    #[error("密码处理失败")]
    PasswordHash,
    #[error("数据库错误: {0}")]
    Repository(String),
}

impl From<AuthRepositoryError> for AuthError {
    fn from(error: AuthRepositoryError) -> Self {
        match error {
            AuthRepositoryError::Database(message) => Self::Repository(message),
            AuthRepositoryError::UsernameTaken => Self::UsernameTaken,
            AuthRepositoryError::NotFound => Self::NotFound,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewAccount {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub tags: Vec<Role>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateAccount {
    pub display_name: Option<String>,
    pub status: Option<UserStatus>,
    pub password: Option<String>,
    pub tags: Option<Vec<Role>>,
}

#[derive(Debug)]
pub(super) struct FailureState {
    pub(super) count: u32,
    pub(super) last_failure: DateTime<Utc>,
}
