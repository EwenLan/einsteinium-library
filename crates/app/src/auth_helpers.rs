use elib_domain::{Role, User};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::auth::{AuthError, MAX_PASSWORD_CHARS, MIN_PASSWORD_CHARS};

pub(super) fn ensure_admin(actor: &User) -> Result<(), AuthError> {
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

pub(super) fn normalize_username(username: &str) -> String {
    username.trim().to_ascii_lowercase()
}

pub(super) fn validate_username(username: &str) -> Result<(), AuthError> {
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

pub(super) fn validate_display_name(display_name: &str) -> Result<(), AuthError> {
    let length = display_name.chars().count();
    if !(1..=64).contains(&length) {
        return Err(AuthError::Validation("显示名称长度应为 1–64 个字符".into()));
    }
    Ok(())
}

pub(super) fn validate_password(
    password: &str,
    username: &str,
    display_name: &str,
) -> Result<(), AuthError> {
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

pub(super) fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub(super) fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(digest)
}
