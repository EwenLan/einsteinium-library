//! 生成馆藏册/用户编码的随机主体；校验/格式化规则在领域层。

use elib_domain::code::{CODE_ALPHABET, CODE_BODY_LEN, CodeKind, format_code};
use rand_core::{OsRng, RngCore};

const ALPHABET_LEN: u32 = 28;

/// 生成一个完整编码；随机源使用操作系统 CSPRNG，不使用自增或时间。
pub fn generate_code(kind: CodeKind) -> Option<String> {
    let mut rng = OsRng;
    let limit = u32::MAX - (u32::MAX % ALPHABET_LEN);
    let mut body = String::with_capacity(CODE_BODY_LEN);
    while body.len() < CODE_BODY_LEN {
        let value = rng.next_u32();
        if value >= limit {
            continue;
        }
        if let Some(ch) = CODE_ALPHABET.chars().nth((value % ALPHABET_LEN) as usize) {
            body.push(ch);
        }
    }
    format_code(kind, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use elib_domain::code::is_valid_code;

    #[test]
    fn generated_codes_are_fixed_and_valid() {
        for _ in 0..100 {
            let code = generate_code(CodeKind::User).expect("user code");
            assert_eq!(code.len(), 14);
            assert!(is_valid_code(CodeKind::User, &code));
        }
    }
}
