//! 馆藏册/用户人类可读编码：`CP-XXXXXXXX-CC`、`PT-XXXXXXXX-CC`。

use serde::{Deserialize, Serialize};

/// 28 个字符；排除易混淆的 B/G/I/L/O/S/U/Z。
pub const CODE_ALPHABET: &str = "0123456789ACDEFHJKMNPQRTVWXY";
pub const CODE_BODY_LEN: usize = 8;
pub const CODE_PREFIX_ITEM: &str = "CP";
pub const CODE_PREFIX_USER: &str = "PT";
const CHECK_MODULUS: i64 = 97;
const CHECK_BASE: i64 = 98;
const DECIMAL_FACTOR: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeKind {
    Item,
    User,
}

impl CodeKind {
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Item => CODE_PREFIX_ITEM,
            Self::User => CODE_PREFIX_USER,
        }
    }
}

/// 把随机主体编码成完整的人读编码；主体必须为 8 个字母表内字符。
pub fn format_code(kind: CodeKind, body: &str) -> Option<String> {
    if !is_valid_body(body) {
        return None;
    }
    let digits = check_digits(kind.prefix(), body)?;
    Some(format!("{}-{}-{}", kind.prefix(), body, digits))
}

pub fn is_valid_body(body: &str) -> bool {
    body.chars().count() == CODE_BODY_LEN && body.chars().all(is_alphabet_char)
}

pub fn is_alphabet_char(ch: char) -> bool {
    CODE_ALPHABET.contains(ch)
}

pub fn is_valid_code(kind: CodeKind, code: &str) -> bool {
    let Some((prefix, rest)) = code.split_once('-') else {
        return false;
    };
    if prefix != kind.prefix() {
        return false;
    }
    let Some((body, check)) = rest.split_once('-') else {
        return false;
    };
    if check.len() != 2 || !check.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    format_code(kind, body).is_some_and(|expected| expected == code)
}

/// 从完整编码中取主体，供后续二维码/绑定使用。
pub fn code_body(code: &str) -> Option<&str> {
    let (_, rest) = code.split_once('-')?;
    let (body, _) = rest.split_once('-')?;
    is_valid_body(body).then_some(body)
}

fn check_digits(prefix: &str, body: &str) -> Option<String> {
    let mut n: i64 = 0;
    for ch in prefix.chars().chain(body.chars()) {
        let value = CODE_ALPHABET.find(ch)? as i64;
        n = n
            .checked_mul(CODE_ALPHABET.len() as i64)?
            .checked_add(value)?;
    }
    let check = CHECK_BASE - (n.checked_mul(DECIMAL_FACTOR)? % CHECK_MODULUS);
    Some(format!("{check:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_examples_validate() {
        assert!(is_valid_code(CodeKind::Item, "CP-7K3M9Q2X-96"));
        assert!(is_valid_code(CodeKind::User, "PT-H4N8R2WY-98"));
        assert!(!is_valid_code(CodeKind::Item, "PT-H4N8R2WY-98"));
        assert!(!is_valid_code(CodeKind::Item, "CP-7K3M9Q2X-95"));
        assert!(!is_valid_code(CodeKind::Item, "CP-7K3M9Q2X-9"));
    }

    #[test]
    fn ambiguous_letters_are_not_in_body() {
        for ch in ['B', 'G', 'I', 'L', 'O', 'S', 'U', 'Z'] {
            assert!(!CODE_ALPHABET.contains(ch), "{ch}");
        }
    }
}
