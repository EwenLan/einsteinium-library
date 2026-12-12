#[cfg(test)]
mod tests {
    use crate::auth::auth_helpers::*;
    use crate::auth::*;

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
