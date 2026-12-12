use std::net::SocketAddr;

use crate::{certgen, console, embed, firewall};

pub(crate) struct BannerContext<'a> {
    pub https_enabled: bool,
    pub web_port: u16,
    pub home: &'a embed::RuntimeHome,
    pub bootstrapped: bool,
    pub tls: &'a certgen::TlsOutcome,
    pub listeners: &'a [(SocketAddr, std::net::TcpListener)],
}

/// 打印防火墙规则处理结果（仅 Windows 会产生 Ensured/Failed）。
pub(crate) fn log_firewall_outcome(outcome: firewall::FirewallOutcome) {
    match outcome {
        firewall::FirewallOutcome::Disabled => {
            tracing::debug!("已关闭 Windows 防火墙规则管理（[server].manage_firewall = false）");
        }
        firewall::FirewallOutcome::Unsupported => {
            tracing::debug!("非 Windows 平台，跳过防火墙入站规则");
        }
        firewall::FirewallOutcome::Ensured {
            ports,
            profile,
            updated,
        } => {
            tracing::info!(
                rule = firewall::RULE_NAME,
                %ports,
                %profile,
                updated,
                "Windows 入站防火墙规则已就绪"
            );
        }
        firewall::FirewallOutcome::Failed { reason, hint } => {
            tracing::warn!(
                %reason,
                %hint,
                "未能写入 Windows 入站防火墙规则；若手机无法访问，请按提示以管理员身份运行一次"
            );
        }

        firewall::FirewallOutcome::AlreadyApplied { ports, profile } => {
            tracing::debug!(
                rule = firewall::RULE_NAME,
                %ports,
                %profile,
                "防火墙规则已是最新（端口/profile 未变），本次不做改动"
            );
        }
    }
}

struct BannerUrls {
    admin: (String, Option<String>),
    mobile: (String, Option<String>),
    setup: (String, Option<String>),
}

pub(crate) fn print_banner(context: &BannerContext<'_>) {
    let scheme = if context.https_enabled {
        "https"
    } else {
        "http"
    };
    let urls = build_urls(context, scheme);
    print_header();
    print_urls(&urls, scheme, context.web_port, context.listeners);
    print_console();
    print_runtime(context);
}

fn build_urls(context: &BannerContext<'_>, scheme: &str) -> BannerUrls {
    let secondary = context.tls.secondary_host.as_deref();
    let url = |suffix: &str| {
        (
            format!(
                "{scheme}://{}:{}{suffix}",
                context.tls.host, context.web_port
            ),
            secondary.map(|host| format!("{scheme}://{host}:{}{suffix}", context.web_port)),
        )
    };
    BannerUrls {
        admin: url("/"),
        mobile: url("/m/"),
        setup: url("/setup"),
    }
}

fn print_header() {
    println!();
    println!("  Einsteinium Library · 馆藏管理与扫码采编");
    println!("  ------------------------------------------------");
}

fn print_urls(
    urls: &BannerUrls,
    scheme: &str,
    web_port: u16,
    listeners: &[(SocketAddr, std::net::TcpListener)],
) {
    println!("  管理端:   {}", urls.admin.0);
    print_extra_url(urls.admin.1.as_deref());
    println!("  手机端:   {}", urls.mobile.0);
    print_extra_url(urls.mobile.1.as_deref());
    println!("  手机设置: {}", urls.setup.0);
    print_extra_url(urls.setup.1.as_deref());
    let listening = listeners
        .iter()
        .map(|(addr, _)| addr.to_string())
        .collect::<Vec<_>>()
        .join("  ");
    println!("  监听:     {scheme} {listening}（端口 {web_port}，按路径区分两套页面）");
}

fn print_console() {
    let state = console::state();
    if state.code_page == 0 {
        return;
    }
    let ansi = if state.ansi {
        "可用"
    } else {
        "已关闭（控制台不支持 VT 转义）"
    };
    println!(
        "  控制台:   代码页 {}（UTF-8）· ANSI 颜色 {ansi}",
        state.code_page
    );
}

fn print_runtime(context: &BannerContext<'_>) {
    let https = if context.https_enabled {
        "已启用"
    } else {
        "未启用（仅拍照/手输）"
    };
    println!("  HTTPS:    {https}");
    println!("  运行目录: {}", context.home.dir.display());
    if context.home.used_fallback {
        println!("            （程序目录不可写，已改用用户数据目录；可用 ELIB_HOME 指定）");
    }
    if context.tls.generated {
        let ca = if context.tls.new_ca {
            "（新建 CA，手机需安装描述文件）"
        } else {
            "（沿用原 CA）"
        };
        println!("  证书:     已按当前地址 {} 生成{ca}", context.tls.host);
    }
    if context.bootstrapped {
        println!(
            "  初始账号: {} / {}（请立即修改密码）",
            elib_app::BOOTSTRAP_ADMIN_USERNAME,
            elib_app::BOOTSTRAP_ADMIN_PASSWORD
        );
    }
    println!("  提示:     手机与电脑需在同一 Wi-Fi；首次查询需能访问书目源。");
    println!();
}

/// 打印"另一族地址"那一行（与上一行的标签缩进对齐）。
fn print_extra_url(url: Option<&str>) {
    if let Some(url) = url {
        println!("            {url}");
    }
}
