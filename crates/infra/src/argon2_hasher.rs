use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher as _, PasswordVerifier, Version,
    password_hash::SaltString,
};
use elib_app::{PasswordHashError, PasswordHasher};
use rand_core::OsRng;

/// OWASP 推荐参数：Argon2id, m=19 MiB, t=2, p=1，随机盐由 PHC 字符串保存。
pub struct Argon2PasswordHasher {
    argon2: Argon2<'static>,
}

impl Default for Argon2PasswordHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Argon2PasswordHasher {
    pub fn new() -> Self {
        let params = Params::new(19 * 1024, 2, 1, None).expect("Argon2 参数固定为合法值");
        Self {
            argon2: Argon2::new(Algorithm::Argon2id, Version::V0x13, params),
        }
    }
}

impl PasswordHasher for Argon2PasswordHasher {
    fn hash_password(&self, password: &str) -> Result<String, PasswordHashError> {
        let salt = SaltString::generate(&mut OsRng);
        self.argon2
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|error| PasswordHashError::Hash(error.to_string()))
    }

    fn verify_password(&self, password: &str, password_hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(password_hash) else {
            return false;
        };
        self.argon2
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_with_salt() {
        let hasher = Argon2PasswordHasher::new();
        let first = hasher
            .hash_password("correct-horse-battery-staple")
            .unwrap();
        let second = hasher
            .hash_password("correct-horse-battery-staple")
            .unwrap();
        assert_ne!(first, second, "same password must get different salts");
        assert!(hasher.verify_password("correct-horse-battery-staple", &first));
        assert!(!hasher.verify_password("wrong-password", &first));
        assert!(!hasher.verify_password("correct-horse-battery-staple", "not-a-hash"));
    }
}
