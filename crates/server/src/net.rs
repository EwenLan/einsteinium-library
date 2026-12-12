//! 本机地址探测与监听地址解析（IPv4 + IPv6）。
//!
//! 服务默认同时监听 IPv4 与 IPv6（`[server].bind` + `[server].bind_ipv6`），
//! 所以这里需要：
//! - 解析监听地址列表（双栈、可关闭某一族）；
//! - 探测本机的局域网 IPv4 / 全局 IPv6，供证书 SAN 与终端地址使用；
//! - 统一 IPv6 的 URL 写法（`[240e:...]`）。
//!
//! 探测只用标准库 + `local-ip-address` 的网卡枚举，不做任何外部请求。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// 地址族：决定二维码 / 主地址用哪一族。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressFamily {
    V4,
    V6,
}

impl AddressFamily {
    /// 解析配置值：`ipv4` / `ipv6`（大小写不敏感）。
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "ipv6" | "v6" => Ok(Self::V6),
            "ipv4" | "v4" => Ok(Self::V4),
            other => anyhow::bail!("[server].address_family 只能是 ipv4 或 ipv6，当前是 {other:?}"),
        }
    }
}

/// 本机探测到的可用地址。
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalAddresses {
    pub ipv4: Option<Ipv4Addr>,
    pub ipv6: Option<Ipv6Addr>,
}

impl LocalAddresses {
    pub fn get(self, family: AddressFamily) -> Option<IpAddr> {
        match family {
            AddressFamily::V4 => self.ipv4.map(IpAddr::V4),
            AddressFamily::V6 => self.ipv6.map(IpAddr::V6),
        }
    }
}

/// 虚拟/隧道网卡的名字特征：探测对外地址时优先跳过，避免给出 VMware/Hyper-V 的地址。
const VIRTUAL_HINTS: [&str; 10] = [
    "vethernet",
    "hyper-v",
    "vmware",
    "virtual",
    "virtualbox",
    "docker",
    "wsl",
    "tailscale",
    "zerotier",
    "vpn",
];

/// 探测本机的局域网 IPv4 与全局 IPv6。
pub fn detect_local() -> LocalAddresses {
    let mut best_v4: Option<(u8, Ipv4Addr)> = None;
    let mut best_v6: Option<(u8, Ipv6Addr)> = None;

    let Ok(interfaces) = local_ip_address::list_afinet_netifas() else {
        return LocalAddresses::default();
    };

    for (name, address) in interfaces {
        let looks_virtual = {
            let lower = name.to_ascii_lowercase();
            VIRTUAL_HINTS.iter().any(|hint| lower.contains(hint))
        };
        match address {
            IpAddr::V4(v4) => {
                if v4.is_loopback() || v4.is_unspecified() || v4.is_link_local() {
                    continue;
                }
                let score = score_v4(v4, looks_virtual);
                if best_v4.is_none_or(|(best, _)| score > best) {
                    best_v4 = Some((score, v4));
                }
            }
            IpAddr::V6(v6) => {
                if v6.is_loopback() || v6.is_unspecified() {
                    continue;
                }
                // fe80::/10 链路本地、ff00::/8 组播都不可用于手机访问。
                let first = v6.segments()[0];
                if (first & 0xffc0) == 0xfe80 || (first & 0xff00) == 0xff00 {
                    continue;
                }
                let score = score_v6(v6, looks_virtual);
                if best_v6.is_none_or(|(best, _)| score > best) {
                    best_v6 = Some((score, v6));
                }
            }
        }
    }

    LocalAddresses {
        ipv4: best_v4.map(|(_, address)| address),
        ipv6: best_v6.map(|(_, address)| address),
    }
}

/// IPv4 打分：物理网卡 + 私有地址优先（和之前 gen-cert 脚本的取舍一致）。
fn score_v4(address: Ipv4Addr, looks_virtual: bool) -> u8 {
    let mut score = 0;
    if !looks_virtual {
        score += 20;
    }
    if address.is_private() {
        score += 50;
    }
    if !address.is_link_local() {
        score += 5;
    }
    score
}

/// IPv6 打分：全局单播（2000::/3）优先于 ULA；物理网卡优先。
fn score_v6(address: Ipv6Addr, looks_virtual: bool) -> u8 {
    let mut score = 0;
    if !looks_virtual {
        score += 20;
    }
    // 全局单播 2000::/3（`Ipv6Addr::is_global` 在 stable 上还未稳定）。
    if (address.segments()[0] & 0xe000) == 0x2000 {
        score += 50;
    } else {
        score += 10;
    }
    score
}

/// 主地址：`address_family` 指定的那一族优先，没有就退回另一族，再没有就用回环。
pub fn pick_primary(local: LocalAddresses, family: AddressFamily) -> (IpAddr, Option<IpAddr>) {
    let preferred = local.get(family);
    let fallback = local.get(other_family(family));
    match (preferred, fallback) {
        (Some(preferred), other) => (preferred, other),
        (None, Some(fallback)) => (fallback, None),
        (None, None) => (
            match family {
                AddressFamily::V4 => IpAddr::V4(Ipv4Addr::LOCALHOST),
                AddressFamily::V6 => IpAddr::V6(Ipv6Addr::LOCALHOST),
            },
            None,
        ),
    }
}

fn other_family(family: AddressFamily) -> AddressFamily {
    match family {
        AddressFamily::V4 => AddressFamily::V6,
        AddressFamily::V6 => AddressFamily::V4,
    }
}

/// URL / 证书里表示主机：IPv6 必须加方括号。
pub fn format_host(address: IpAddr) -> String {
    match address {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

/// 解析监听地址列表：`bind` 是主地址，`bind_ipv6` 是额外的 IPv6 地址（留空表示不监听 IPv6）。
///
/// - `bind` 写明 IPv6 时不再追加，避免同一地址监听两次；
/// - `bind` 只绑回环 IPv4 时，默认的 `::` 会收窄成 `::1`，避免"只想本机访问"却把 IPv6 暴露到局域网；
/// - `bind_ipv6` 为空时只监听 `bind`。
pub fn bind_addresses(bind: &str, bind_ipv6: &str) -> anyhow::Result<Vec<IpAddr>> {
    let primary: IpAddr = bind
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("[server].bind 不是合法 IP 地址：{bind}"))?;
    let mut addresses = vec![primary];

    if primary.is_ipv4() {
        let extra = bind_ipv6.trim();
        if !extra.is_empty() {
            let extra = if extra == "::" && primary.is_loopback() {
                "::1"
            } else {
                extra
            };
            let address: IpAddr = extra
                .parse()
                .map_err(|_| anyhow::anyhow!("[server].bind_ipv6 不是合法 IPv6 地址：{extra}"))?;
            if !address.is_ipv6() {
                anyhow::bail!("[server].bind_ipv6 必须是 IPv6 地址：{extra}");
            }
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
    }

    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_address_family() {
        assert_eq!(AddressFamily::parse("ipv6").unwrap(), AddressFamily::V6);
        assert_eq!(AddressFamily::parse("IPv4").unwrap(), AddressFamily::V4);
        assert_eq!(
            AddressFamily::parse("").unwrap(),
            AddressFamily::V6,
            "默认 IPv6"
        );
        assert!(AddressFamily::parse("ipx").is_err());
    }

    #[test]
    fn formats_ipv6_hosts_with_brackets() {
        assert_eq!(
            format_host(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7))),
            "192.168.1.7"
        );
        let v6: Ipv6Addr = "240e:358:d63f:b00::1".parse().unwrap();
        assert_eq!(format_host(IpAddr::V6(v6)), "[240e:358:d63f:b00::1]");
    }

    #[test]
    fn builds_dual_stack_bind_list() {
        let both = bind_addresses("0.0.0.0", "::").unwrap();
        assert_eq!(both.len(), 2);
        assert!(both.iter().any(|ip| ip.is_ipv4()));
        assert!(both.iter().any(|ip| ip.is_ipv6()));

        let v4_only = bind_addresses("0.0.0.0", "").unwrap();
        assert_eq!(v4_only, vec![IpAddr::V4(Ipv4Addr::UNSPECIFIED)]);

        // bind 自己就是 IPv6 时不再追加。
        let v6_bind = bind_addresses("::", "::").unwrap();
        assert_eq!(v6_bind, vec![IpAddr::V6(Ipv6Addr::UNSPECIFIED)]);

        assert!(bind_addresses("not-an-ip", "::").is_err());
        assert!(
            bind_addresses("0.0.0.0", "127.0.0.1").is_err(),
            "bind_ipv6 必须是 IPv6"
        );

        // 只监听回环 IPv4 时，默认的 :: 收窄为 ::1，避免把 IPv6 暴露到局域网。
        let loopback = bind_addresses("127.0.0.1", "::").unwrap();
        assert_eq!(
            loopback,
            vec![
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST)
            ]
        );
    }

    #[test]
    fn prefers_requested_family_then_falls_back() {
        let local = LocalAddresses {
            ipv4: Some(Ipv4Addr::new(192, 168, 1, 7)),
            ipv6: Some("240e:358:d63f:b00::1".parse().unwrap()),
        };

        let (primary, secondary) = pick_primary(local, AddressFamily::V6);
        assert!(primary.is_ipv6());
        assert!(secondary.is_some_and(|ip| ip.is_ipv4()));

        let (primary, secondary) = pick_primary(local, AddressFamily::V4);
        assert!(primary.is_ipv4());
        assert!(secondary.is_some_and(|ip| ip.is_ipv6()));

        // 只有 IPv4 时，要求 IPv6 也退回 IPv4。
        let only_v4 = LocalAddresses {
            ipv4: Some(Ipv4Addr::new(192, 168, 1, 7)),
            ipv6: None,
        };
        let (primary, secondary) = pick_primary(only_v4, AddressFamily::V6);
        assert!(primary.is_ipv4());
        assert!(secondary.is_none());

        // 都没有 → 回环。
        let (primary, _) = pick_primary(LocalAddresses::default(), AddressFamily::V6);
        assert!(primary.is_loopback());
    }
}
