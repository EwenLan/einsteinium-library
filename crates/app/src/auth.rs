use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use elib_domain::code::CodeKind;
use elib_domain::{Role, User, UserStatus};
use uuid::Uuid;

use crate::Clock;
use crate::code::generate_code;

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

#[path = "auth_helpers.rs"]
mod auth_helpers;
#[path = "auth_types.rs"]
mod auth_types;

use auth_helpers::{
    ensure_admin, hash_token, normalize_tags, normalize_username, random_token,
    validate_display_name, validate_password, validate_username,
};
pub use auth_types::*;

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
        let stored = self.verify_credentials(&username, password, now).await?;
        self.clear_failures(&username);
        self.create_login_session(stored, now).await
    }

    async fn verify_credentials(
        &self,
        username: &str,
        password: &str,
        now: DateTime<Utc>,
    ) -> Result<StoredUser, AuthError> {
        let Some(stored) = self.users.find_by_username(username).await? else {
            self.record_failure(username, now);
            return Err(AuthError::InvalidCredentials);
        };
        if !stored.user.status.is_active()
            || !self.hasher.verify_password(password, &stored.password_hash)
        {
            self.record_failure(username, now);
            return Err(AuthError::InvalidCredentials);
        }
        Ok(stored)
    }

    async fn create_login_session(
        &self,
        stored: StoredUser,
        now: DateTime<Utc>,
    ) -> Result<LoginOutcome, AuthError> {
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
            user_code: generate_code(CodeKind::User),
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
            user_code: generate_code(CodeKind::User),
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
            self.apply_display_name(id, display_name, now).await?;
        }
        if let Some(status) = input.status {
            changed_sensitive |= self.apply_status(id, status, now).await?;
        }
        if let Some(password) = input.password {
            self.apply_password(id, &stored, password, now).await?;
            changed_sensitive = true;
        }
        if let Some(tags) = input.tags {
            changed_sensitive |= self.apply_tags(actor, id, tags, now).await?;
        }
        if changed_sensitive {
            self.sessions.delete_by_user(id).await?;
        }
        let Some(updated) = self.users.find_by_id(id).await? else {
            return Err(AuthError::NotFound);
        };
        Ok(updated.user)
    }

    async fn apply_display_name(
        &self,
        id: &str,
        display_name: String,
        now: DateTime<Utc>,
    ) -> Result<(), AuthError> {
        let display_name = display_name.trim().to_string();
        validate_display_name(&display_name)?;
        self.users
            .update_display_name(id, &display_name, now)
            .await
            .map_err(AuthError::from)
    }

    async fn apply_status(
        &self,
        id: &str,
        status: UserStatus,
        now: DateTime<Utc>,
    ) -> Result<bool, AuthError> {
        let deactivated = !status.is_active();
        self.users.update_status(id, status, now).await?;
        Ok(deactivated)
    }

    async fn apply_password(
        &self,
        id: &str,
        stored: &StoredUser,
        password: String,
        now: DateTime<Utc>,
    ) -> Result<(), AuthError> {
        validate_password(&password, &stored.user.username, &stored.user.display_name)?;
        let password_hash = self
            .hasher
            .hash_password(&password)
            .map_err(|_| AuthError::PasswordHash)?;
        self.users
            .update_password(id, &password_hash, now)
            .await
            .map_err(AuthError::from)
    }

    async fn apply_tags(
        &self,
        actor: &User,
        id: &str,
        tags: Vec<Role>,
        now: DateTime<Utc>,
    ) -> Result<bool, AuthError> {
        let tags = normalize_tags(tags)?;
        if actor.id == id && !tags.contains(&Role::Admin) {
            return Err(AuthError::Validation("不能移除自己的系统管理员标签".into()));
        }
        self.users.update_tags(id, &tags, now).await?;
        Ok(true)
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

#[cfg(test)]
#[path = "auth_tests.rs"]
mod auth_tests;
