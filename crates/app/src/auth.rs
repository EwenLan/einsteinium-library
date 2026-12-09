use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use elib_domain::{Role, User, UserStatus};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::Clock;

const SESSION_HOURS: i64 = 12;
const MAX_LOGIN_FAILURES: u32 = 5;
const FAILURE_WINDOW_MINUTES: i64 = 15;
const MIN_PASSWORD_CHARS: usize = 12;
const MAX_PASSWORD_CHARS: usize = 128;

/// 发行版首次启动自动创建的管理员账号。
///
/// 这是一个**公开的初始口令**：部署后必须立刻用 `POST /api/v1/auth/change-password`
/// 或 `elib-server admin reset-password` 改掉，服务启动横幅也会明确提示。
pub const BOOTSTRAP_ADMIN_USERNAME: &str = "admin";
pub const BOOTSTRAP_ADMIN_DISPLAY_NAME: &str = "管理员";
pub const BOOTSTRAP_ADMIN_PASSWORD: &str = "Changeme_123";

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
struct FailureState {
    count: u32,
    last_failure: DateTime<Utc>,
}

pub struct AuthService {
    users: Arc<dyn UserRepository>,
    sessions: Arc<dyn SessionRepository>,
    hasher: Arc<dyn PasswordHasher>,
    clock: Arc<dyn Clock>,
    failures: Mutex<HashMap<String, FailureState>>,
}

impl AuthService {
    pub fn new(
        users: Arc<dyn UserRepository>,
        sessions: Arc<dyn SessionRepository>,
        hasher: Arc<dyn PasswordHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            users,
            sessions,
            hasher,
            clock,
            failures: Mutex::new(HashMap::new()),
        }
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<LoginOutcome, AuthError> {
        let username = normalize_username(username);
        if username.is_empty() || password.is_empty() {
            return Err(AuthError::InvalidCredentials);
        }

        let now = self.clock.now();
        self.check_lockout(&username, now);
        if self.is_locked_out(&username, now) {
            return Err(AuthError::TooManyAttempts);
        }

        let Some(stored) = self.users.find_by_username(&username).await? else {
            self.record_failure(&username, now);
            return Err(AuthError::InvalidCredentials);
        };

        if !stored.user.status.is_active()
            || !self.hasher.verify_password(password, &stored.password_hash)
        {
            self.record_failure(&username, now);
            return Err(AuthError::InvalidCredentials);
        }

        self.clear_failures(&username);

        let token = random_token();
        let csrf_token = random_token();
        let session = SessionRecord {
            id: Uuid::now_v7().to_string(),
            user_id: stored.user.id.clone(),
            token_hash: hash_token(&token),
            csrf_token: csrf_token.clone(),
            created_at: now,
            last_seen_at: now,
            expires_at: now + Duration::hours(SESSION_HOURS),
        };

        self.sessions.create(&session).await?;
        self.users.touch_last_login(&stored.user.id, now).await?;

        let mut user = stored.user;
        user.last_login_at = Some(now.to_rfc3339());

        Ok(LoginOutcome {
            context: AuthContext {
                user,
                session_id: session.id,
                csrf_token,
            },
            token,
            expires_at: session.expires_at,
        })
    }

    pub async fn authenticate(&self, token: &str) -> Result<Option<AuthContext>, AuthError> {
        let now = self.clock.now();
        let Some(session) = self.sessions.find_by_token_hash(&hash_token(token)).await? else {
            return Ok(None);
        };

        if session.expires_at <= now {
            self.sessions.delete(&session.id).await?;
            return Ok(None);
        }

        let Some(stored) = self.users.find_by_id(&session.user_id).await? else {
            return Ok(None);
        };
        if !stored.user.status.is_active() {
            return Ok(None);
        }

        // 滑动续期：最多每 5 分钟写一次，避免每个请求都写库。
        if now - session.last_seen_at > Duration::minutes(5) {
            self.sessions.touch(&session.id, now).await?;
        }

        Ok(Some(AuthContext {
            user: stored.user,
            session_id: session.id,
            csrf_token: session.csrf_token,
        }))
    }

    pub async fn logout(&self, session_id: &str) -> Result<(), AuthError> {
        self.sessions.delete(session_id).await?;
        Ok(())
    }

    /// 供 CLI 首次初始化管理员；不经过 HTTP，不需要 actor。
    pub async fn create_admin(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
    ) -> Result<User, AuthError> {
        let username = normalize_username(username);
        validate_username(&username)?;
        let display_name = display_name.trim().to_string();
        validate_display_name(&display_name)?;
        validate_password(password, &username, &display_name)?;

        let password_hash = self
            .hasher
            .hash_password(password)
            .map_err(|_| AuthError::PasswordHash)?;

        let now = self.clock.now();
        let user = User {
            id: Uuid::now_v7().to_string(),
            username,
            display_name,
            tags: vec![Role::Admin],
            status: UserStatus::Active,
            created_at: now.to_rfc3339(),
            last_login_at: None,
        };
        self.users.insert(&user, &password_hash).await?;
        Ok(user)
    }

    /// 首次启动（库中没有任何可用账号）时创建初始管理员；已有账号则返回 `None`。
    ///
    /// 幂等：服务每次启动都可调用，只有空库那一次会真正写入。
    pub async fn bootstrap_admin(&self) -> Result<Option<User>, AuthError> {
        if !self.users.list_accounts().await?.is_empty() {
            return Ok(None);
        }
        self.create_admin(
            BOOTSTRAP_ADMIN_USERNAME,
            BOOTSTRAP_ADMIN_DISPLAY_NAME,
            BOOTSTRAP_ADMIN_PASSWORD,
        )
        .await
        .map(Some)
    }

    /// 供 CLI 重置密码；会吊销该用户全部会话。
    pub async fn reset_password_for_username(
        &self,
        username: &str,
        new_password: &str,
    ) -> Result<User, AuthError> {
        let username = normalize_username(username);
        let Some(stored) = self.users.find_by_username(&username).await? else {
            return Err(AuthError::NotFound);
        };
        validate_password(
            new_password,
            &stored.user.username,
            &stored.user.display_name,
        )?;
        let password_hash = self
            .hasher
            .hash_password(new_password)
            .map_err(|_| AuthError::PasswordHash)?;
        self.users
            .update_password(&stored.user.id, &password_hash, self.clock.now())
            .await?;
        self.sessions.delete_by_user(&stored.user.id).await?;
        Ok(stored.user)
    }

    pub async fn list_accounts(&self, actor: &User) -> Result<Vec<User>, AuthError> {
        ensure_admin(actor)?;
        Ok(self.users.list_accounts().await?)
    }

    pub async fn create_account(&self, actor: &User, input: NewAccount) -> Result<User, AuthError> {
        ensure_admin(actor)?;

        let username = normalize_username(&input.username);
        validate_username(&username)?;
        let display_name = input.display_name.trim().to_string();
        validate_display_name(&display_name)?;
        validate_password(&input.password, &username, &display_name)?;
        let tags = normalize_tags(input.tags)?;

        let password_hash = self
            .hasher
            .hash_password(&input.password)
            .map_err(|_| AuthError::PasswordHash)?;

        let now = self.clock.now();
        let user = User {
            id: Uuid::now_v7().to_string(),
            username,
            display_name,
            tags,
            status: UserStatus::Active,
            created_at: now.to_rfc3339(),
            last_login_at: None,
        };

        self.users.insert(&user, &password_hash).await?;
        Ok(user)
    }

    pub async fn update_account(
        &self,
        actor: &User,
        id: &str,
        input: UpdateAccount,
    ) -> Result<User, AuthError> {
        ensure_admin(actor)?;
        let Some(stored) = self.users.find_by_id(id).await? else {
            return Err(AuthError::NotFound);
        };

        let now = self.clock.now();
        let mut changed_sensitive = false;

        if let Some(display_name) = input.display_name {
            let display_name = display_name.trim().to_string();
            validate_display_name(&display_name)?;
            self.users
                .update_display_name(id, &display_name, now)
                .await?;
        }

        if let Some(status) = input.status {
            self.users.update_status(id, status, now).await?;
            if !status.is_active() {
                changed_sensitive = true;
            }
        }

        if let Some(password) = input.password {
            validate_password(&password, &stored.user.username, &stored.user.display_name)?;
            let password_hash = self
                .hasher
                .hash_password(&password)
                .map_err(|_| AuthError::PasswordHash)?;
            self.users.update_password(id, &password_hash, now).await?;
            changed_sensitive = true;
        }

        if let Some(tags) = input.tags {
            let tags = normalize_tags(tags)?;
            if actor.id == id && !tags.contains(&Role::Admin) {
                return Err(AuthError::Validation("不能移除自己的系统管理员标签".into()));
            }
            self.users.update_tags(id, &tags, now).await?;
            changed_sensitive = true;
        }

        if changed_sensitive {
            self.sessions.delete_by_user(id).await?;
        }

        let Some(updated) = self.users.find_by_id(id).await? else {
            return Err(AuthError::NotFound);
        };
        Ok(updated.user)
    }

    pub async fn delete_account(&self, actor: &User, id: &str) -> Result<(), AuthError> {
        ensure_admin(actor)?;
        if actor.id == id {
            return Err(AuthError::Validation("不能删除当前登录账号".into()));
        }
        if self.users.find_by_id(id).await?.is_none() {
            return Err(AuthError::NotFound);
        }
        let now = self.clock.now();
        self.users.soft_delete(id, now).await?;
        self.sessions.delete_by_user(id).await?;
        Ok(())
    }

    pub async fn change_password(
        &self,
        user_id: &str,
        current_password: &str,
        new_password: &str,
    ) -> Result<(), AuthError> {
        let Some(stored) = self.users.find_by_id(user_id).await? else {
            return Err(AuthError::NotFound);
        };
        if !self
            .hasher
            .verify_password(current_password, &stored.password_hash)
        {
            return Err(AuthError::InvalidCredentials);
        }
        validate_password(
            new_password,
            &stored.user.username,
            &stored.user.display_name,
        )?;
        let password_hash = self
            .hasher
            .hash_password(new_password)
            .map_err(|_| AuthError::PasswordHash)?;
        self.users
            .update_password(user_id, &password_hash, self.clock.now())
            .await?;
        self.sessions.delete_by_user(user_id).await?;
        Ok(())
    }

    fn check_lockout(&self, username: &str, now: DateTime<Utc>) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(state) = failures.get_mut(username)
            && now - state.last_failure > Duration::minutes(FAILURE_WINDOW_MINUTES)
        {
            failures.remove(username);
        }
    }

    fn record_failure(&self, username: &str, now: DateTime<Utc>) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = failures
            .entry(username.to_string())
            .or_insert(FailureState {
                count: 0,
                last_failure: now,
            });
        entry.count += 1;
        entry.last_failure = now;
    }

    fn clear_failures(&self, username: &str) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        failures.remove(username);
    }

    fn is_locked_out(&self, username: &str, now: DateTime<Utc>) -> bool {
        let failures = self
            .failures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        failures.get(username).is_some_and(|state| {
            state.count >= MAX_LOGIN_FAILURES
                && now - state.last_failure <= Duration::minutes(FAILURE_WINDOW_MINUTES)
        })
    }
}

fn ensure_admin(actor: &User) -> Result<(), AuthError> {
    if actor.can_manage_users() {
        Ok(())
    } else {
        Err(AuthError::Forbidden)
    }
}

pub fn normalize_tags(tags: Vec<Role>) -> Result<Vec<Role>, AuthError> {
    let mut seen = Vec::new();
    for tag in tags {
        if !seen.contains(&tag) {
            seen.push(tag);
        }
    }
    if seen.is_empty() {
        return Err(AuthError::Validation("至少需要一个权限标签".into()));
    }
    Ok(seen)
}

fn normalize_username(username: &str) -> String {
    username.trim().to_ascii_lowercase()
}

fn validate_username(username: &str) -> Result<(), AuthError> {
    if !(3..=32).contains(&username.len()) {
        return Err(AuthError::Validation("用户名长度应为 3–32 个字符".into()));
    }
    if !username
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(AuthError::Validation(
            "用户名只能包含字母、数字、点、下划线或连字符".into(),
        ));
    }
    Ok(())
}

fn validate_display_name(display_name: &str) -> Result<(), AuthError> {
    let length = display_name.chars().count();
    if !(1..=64).contains(&length) {
        return Err(AuthError::Validation("显示名称长度应为 1–64 个字符".into()));
    }
    Ok(())
}

fn validate_password(password: &str, username: &str, display_name: &str) -> Result<(), AuthError> {
    let length = password.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&length) {
        return Err(AuthError::Validation(format!(
            "密码长度应为 {MIN_PASSWORD_CHARS}–{MAX_PASSWORD_CHARS} 个字符"
        )));
    }
    if password.eq_ignore_ascii_case(username)
        || (!display_name.is_empty() && password.eq_ignore_ascii_case(display_name))
    {
        return Err(AuthError::Validation(
            "密码不能与用户名或显示名称相同".into(),
        ));
    }
    let common = [
        "password", "123456", "12345678", "qwerty", "admin123", "letmein",
    ];
    if common
        .iter()
        .any(|item| password.to_ascii_lowercase().contains(item))
    {
        return Err(AuthError::Validation("密码过于常见，请更换".into()));
    }
    Ok(())
}

fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_tokens_deterministically() {
        assert_eq!(hash_token("abc"), hash_token("abc"));
        assert_ne!(hash_token("abc"), hash_token("abcd"));
        assert_eq!(hash_token("abc").len(), 64);
    }

    #[test]
    fn password_policy_rejects_short_and_common() {
        assert!(validate_password("short", "librarian", "馆员").is_err());
        assert!(validate_password("password1234", "librarian", "馆员").is_err());
        assert!(validate_password("correct-horse-battery-staple", "librarian", "馆员").is_ok());
    }

    #[test]
    fn username_policy_is_strict() {
        assert!(validate_username("ab").is_err());
        assert!(validate_username("librarian_1").is_ok());
        assert!(validate_username("bad name").is_err());
    }

    #[test]
    fn bootstrap_credentials_satisfy_policies() {
        // 初始口令不能因为密码策略（长度/常见口令）而让首次启动直接失败。
        assert!(validate_username(BOOTSTRAP_ADMIN_USERNAME).is_ok());
        assert!(validate_display_name(BOOTSTRAP_ADMIN_DISPLAY_NAME).is_ok());
        assert!(
            validate_password(
                BOOTSTRAP_ADMIN_PASSWORD,
                BOOTSTRAP_ADMIN_USERNAME,
                BOOTSTRAP_ADMIN_DISPLAY_NAME
            )
            .is_ok(),
            "初始口令必须满足密码策略"
        );
    }
}
