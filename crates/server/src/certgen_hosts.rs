use std::net::IpAddr;

pub(super) fn resolve_hosts(public_host: &str, family: crate::net::AddressFamily) -> ResolvedHosts {
    let normalised = normalise_public_host(public_host);
    if !normalised.is_empty() {
        // 显式指定就只认它，不再自动补本机其他地址。
        let sans = match normalised.parse::<IpAddr>() {
            Ok(address) => vec![format!("ip:{address}")],
            Err(_) => vec![format!("dns:{}", normalised.to_ascii_lowercase())],
        };
        return ResolvedHosts {
            primary: normalised,
            secondary: None,
            sans,
        };
    }

    let local = crate::net::detect_local();
    let (primary_address, secondary_address) = crate::net::pick_primary(local, family);
    let mut sans = vec![format!("ip:{primary_address}")];
    if let Some(address) = secondary_address {
        sans.push(format!("ip:{address}"));
    }
    ResolvedHosts {
        primary: crate::net::format_host(primary_address),
        secondary: secondary_address.map(crate::net::format_host),
        sans,
    }
}

/// 地址解析结果：主地址（二维码 / HTTPS URL）、次地址（另一族，仅展示）、本机 IP 列表（放进证书 SAN）。
pub(super) struct ResolvedHosts {
    pub(super) primary: String,
    pub(super) secondary: Option<String>,
    pub(super) sans: Vec<String>,
}

/// 容错处理常见写法：`https://host:8443/` → `host`。
pub(super) fn normalise_public_host(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host_part = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    // 去掉端口；IPv6 字面量 `[::1]:8443` 保留方括号内的内容。
    if host_part.starts_with('[')
        && let Some(end) = host_part.find(']')
    {
        return host_part[..=end].to_string();
    }
    match host_part.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) => host.to_string(),
        _ => host_part.to_string(),
    }
}
