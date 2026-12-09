use crate::error::DomainError;

/// 把扫码/手输的原始字符串规范化为 13 位图书 ISBN。
///
/// - 去掉连字符、空格与“ISBN”等噪声；
/// - ISBN-10 校验后转换为 978 前缀的 ISBN-13；
/// - 只接受 978/979 开头的 13 位 ISBN。
pub fn normalize_isbn(raw: &str) -> Result<String, DomainError> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || c.eq_ignore_ascii_case(&'x'))
        .map(|c| c.to_ascii_uppercase())
        .collect();

    if cleaned.is_empty() {
        return Err(DomainError::EmptyIsbn);
    }

    // 图书条码常见 EAN-13 + 5 位附加码（价格码），或扫码枪带前后噪声。
    // 先在长串中查找校验通过的 13 位主 ISBN，再尝试 10 位。
    if cleaned.len() > 13 {
        if let Some(isbn13) = find_valid_isbn13_window(&cleaned) {
            return Ok(isbn13);
        }
        if let Some(isbn10) = find_valid_isbn10_window(&cleaned) {
            let core = format!("978{}", &isbn10[..9]);
            let check = ean13_check_digit(&core).ok_or(DomainError::InvalidLength)?;
            return Ok(format!("{core}{check}"));
        }
        return Err(DomainError::InvalidLength);
    }

    match cleaned.len() {
        10 => {
            if !is_valid_isbn10(&cleaned) {
                return Err(DomainError::InvalidIsbn10);
            }
            let core = format!("978{}", &cleaned[..9]);
            let check = ean13_check_digit(&core).ok_or(DomainError::InvalidLength)?;
            Ok(format!("{core}{check}"))
        }
        13 => {
            if !cleaned.starts_with("978") && !cleaned.starts_with("979") {
                return Err(DomainError::NotBookIsbn);
            }
            if !is_valid_isbn13(&cleaned) {
                return Err(DomainError::InvalidIsbn13);
            }
            Ok(cleaned)
        }
        _ => Err(DomainError::InvalidLength),
    }
}

fn find_valid_isbn13_window(value: &str) -> Option<String> {
    for start in 0..=value.len().saturating_sub(13) {
        let candidate = &value[start..start + 13];
        if (candidate.starts_with("978") || candidate.starts_with("979"))
            && is_valid_isbn13(candidate)
        {
            return Some(candidate.to_string());
        }
    }
    None
}

fn find_valid_isbn10_window(value: &str) -> Option<String> {
    for start in 0..=value.len().saturating_sub(10) {
        let candidate = &value[start..start + 10];
        if is_valid_isbn10(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

pub fn is_valid_isbn10(raw: &str) -> bool {
    if raw.len() != 10 {
        return false;
    }
    let mut sum = 0_u32;
    for (index, ch) in raw.chars().enumerate() {
        let value = match ch {
            '0'..='9' => ch.to_digit(10).unwrap_or(0),
            'X' | 'x' if index == 9 => 10,
            _ => return false,
        };
        sum += (10 - index as u32) * value;
    }
    sum.is_multiple_of(11)
}

pub fn is_valid_isbn13(raw: &str) -> bool {
    if raw.len() != 13 || !raw.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let Some(expected) = ean13_check_digit(&raw[..12]) else {
        return false;
    };
    raw.as_bytes()[12] as char == expected
}

/// 对 12 位数字计算 EAN-13 校验位。
fn ean13_check_digit(first_twelve: &str) -> Option<char> {
    if first_twelve.len() != 12 || !first_twelve.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = first_twelve
        .chars()
        .enumerate()
        .map(|(index, ch)| {
            let digit = ch.to_digit(10).unwrap_or(0);
            if index % 2 == 0 { digit } else { digit * 3 }
        })
        .sum();
    let check = (10 - (sum % 10)) % 10;
    char::from_digit(check, 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_hyphenated_isbn13() {
        assert_eq!(
            normalize_isbn("978-0-13-235088-4").unwrap(),
            "9780132350884"
        );
        assert_eq!(
            normalize_isbn(" 978 7 115 42802 8 ").unwrap(),
            "9787115428028"
        );
    }

    #[test]
    fn converts_isbn10_to_isbn13() {
        assert_eq!(normalize_isbn("0132350882").unwrap(), "9780132350884");
    }

    #[test]
    fn rejects_wrong_check_digit() {
        assert_eq!(
            normalize_isbn("9780132350885").unwrap_err(),
            DomainError::InvalidIsbn13
        );
        assert_eq!(
            normalize_isbn("0132350883").unwrap_err(),
            DomainError::InvalidIsbn10
        );
    }

    #[test]
    fn rejects_non_book_ean() {
        assert_eq!(
            normalize_isbn("4006381333931").unwrap_err(),
            DomainError::NotBookIsbn
        );
    }

    #[test]
    fn extracts_main_isbn_from_addon_barcode() {
        assert_eq!(
            normalize_isbn("978711559602490000").unwrap(),
            "9787115596024"
        );
        assert_eq!(
            normalize_isbn("9787115596024 90000").unwrap(),
            "9787115596024"
        );
        assert_eq!(
            normalize_isbn("ISBN 0132350882 90000").unwrap(),
            "9780132350884"
        );
    }

    #[test]
    fn rejects_bad_length() {
        assert_eq!(
            normalize_isbn("123").unwrap_err(),
            DomainError::InvalidLength
        );
        assert_eq!(normalize_isbn("").unwrap_err(), DomainError::EmptyIsbn);
    }

    #[test]
    fn validates_known_isbns() {
        for isbn in [
            "9780132350884",
            "9787115428028",
            "9787020002207",
            "9787544270878",
            "9780321125217",
        ] {
            assert!(is_valid_isbn13(isbn), "{isbn} should be valid");
        }
        assert!(!is_valid_isbn13("9780132350885"));
    }
}
