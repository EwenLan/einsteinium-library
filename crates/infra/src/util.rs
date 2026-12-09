use serde_json::Value;

/// 从 JSON 数组中取第一个非空字符串。
pub(crate) fn first_string_array(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find_map(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn string_array(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn json_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn parse_year(raw: &str) -> Option<i32> {
    let year: String = raw.chars().filter(char::is_ascii_digit).take(4).collect();
    if year.len() == 4 {
        year.parse().ok()
    } else {
        None
    }
}

pub(crate) fn parse_pages(value: &Value) -> Option<i32> {
    match value {
        Value::Number(number) => number.as_i64().and_then(|n| i32::try_from(n).ok()),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub(crate) fn truncate_summary(text: &str) -> String {
    const MAX_CHARS: usize = 1200;
    let mut summary: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if summary.chars().count() > MAX_CHARS {
        summary = summary.chars().take(MAX_CHARS).collect::<String>();
        summary.push('…');
    }
    summary
}

pub(crate) fn normalize_cover_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.starts_with("https://") {
        Some(url.to_string())
    } else {
        url.strip_prefix("http://")
            .map(|rest| format!("https://{rest}"))
    }
}
