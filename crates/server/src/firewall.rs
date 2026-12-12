//! Windows 入站防火墙规则（仅 Windows 编译）。
//!
//! 手机要访问 `http://<IP>:8787` 与 `https://<IP>:8443`，Windows 默认会拦截未放行的入站连接，
//! 表现为"手机一直转圈 / 连接超时"，而本机浏览器却一切正常。
//!
//! 启动时（`[server].manage_firewall = true`，默认）确保存在一条允许这些 TCP 端口的入站规则：
//! - 规则名固定为 [`RULE_NAME`]，便于在"高级安全 Windows Defender 防火墙"里识别或删除；
//! - 已存在则用 `set rule ... new` 刷新端口 / 配置文件（改了端口也能跟上），不存在才 `add rule`；
//! - 写规则需要管理员权限：非管理员时只打印一条**可直接复制**的提示，不影响服务启动；
//! - 非 Windows 平台不编译任何相关代码，行为与之前完全一致。
//!
//! 安全取舍：默认 `profile=any`，因为 Windows 经常把陌生的 Wi-Fi 标记为"公用网络"，
//! 只放行专用/域网络会让手机连不上。只在自己信任的网络里用，或把
//! `[server].firewall_profile` 改成 `private,domain` 来收窄。

use crate::config::Config;

/// 规则名：固定值，方便运维在防火墙界面里找到并删除。
pub const RULE_NAME: &str = "Einsteinium Library";

/// 防火墙规则处理结果（由 `main` 负责按平台打印）。
#[derive(Debug)]
pub enum FirewallOutcome {
    /// 配置里关掉了（`manage_firewall = false`）。
    Disabled,
    /// 非 Windows 平台（只在非 Windows 构造）。
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported,
    /// 规则已就绪。
    Ensured {
        ports: String,
        profile: String,
        /// true = 更新了已有规则，false = 新建。
        updated: bool,
    },
    /// 写入失败（通常是没以管理员身份运行）。
    Failed { reason: String, hint: String },
}

/// 需要放行的端口：HTTP 端口，HTTPS 开启时再加 HTTPS 端口。
pub fn allowed_ports(config: &Config) -> Vec<u16> {
    let mut ports = vec![config.server.http_port];
    if config.server.enable_https {
        ports.push(config.server.https_port);
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// `8787,8443` 形式。
pub fn ports_argument(ports: &[u16]) -> String {
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// 规范化配置文件列表：`" Private , Domain "` → `private,domain`；空值回落 `any`。
pub fn normalize_profile(raw: &str) -> String {
    let cleaned: Vec<String> = raw
        .split(',')
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect();
    if cleaned.is_empty() {
        "any".to_string()
    } else {
        cleaned.join(",")
    }
}

/// 待执行的 `netsh` 参数（不含 `netsh` 本身）。
///
/// 参数按 argv 逐个传递，不拼命令行字符串，避免规则名/描述里的空格与引号问题。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn netsh_arguments(exists: bool, ports: &str, profile: &str) -> Vec<String> {
    let name = format!("name={RULE_NAME}");
    if exists {
        vec![
            "advfirewall".into(),
            "firewall".into(),
            "set".into(),
            "rule".into(),
            name,
            "new".into(),
            format!("localport={ports}"),
            format!("profile={profile}"),
            "enable=yes".into(),
        ]
    } else {
        vec![
            "advfirewall".into(),
            "firewall".into(),
            "add".into(),
            "rule".into(),
            name,
            "dir=in".into(),
            "action=allow".into(),
            "protocol=TCP".into(),
            format!("localport={ports}"),
            format!("profile={profile}"),
            "enable=yes".into(),
            format!("description=Einsteinium Library（局域网 HTTP/HTTPS 访问）"),
        ]
    }
}

/// 给运维手工执行的完整命令（提权失败时打印）。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn manual_add_command(ports: &str, profile: &str) -> String {
    format!(
        "netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow protocol=TCP \
         localport={ports} profile={profile} enable=yes"
    )
}

/// 确保入站规则存在；非 Windows 平台返回 [`FirewallOutcome::Unsupported`]，不执行任何命令。
#[cfg(not(windows))]
pub fn ensure(config: &Config) -> FirewallOutcome {
    // 这里仍然算一次"如果执行会用的参数"，方便非 Windows 上排障与单测覆盖纯逻辑。
    let ports = ports_argument(&allowed_ports(config));
    let profile = normalize_profile(&config.server.firewall_profile);
    tracing::debug!(
        rule = RULE_NAME,
        %ports,
        %profile,
        "非 Windows 平台：不写入防火墙规则（仅 Windows 提供该能力）"
    );
    FirewallOutcome::Unsupported
}

/// 确保入站规则存在（Windows）。
#[cfg(windows)]
pub fn ensure(config: &Config) -> FirewallOutcome {
    if !config.server.manage_firewall {
        return FirewallOutcome::Disabled;
    }

    let ports = ports_argument(&allowed_ports(config));
    let profile = normalize_profile(&config.server.firewall_profile);

    // 用 `show rule` 的退出码判断是否已有同名规则：netsh 找不到规则时退出码为 1，
    // 与输出语言无关，比解析文本可靠。
    let exists = run_netsh(&[
        "advfirewall".into(),
        "firewall".into(),
        "show".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ])
    .map(|output| output.status.success())
    .unwrap_or(false);

    let arguments = netsh_arguments(exists, &ports, &profile);
    match run_netsh(&arguments) {
        Ok(output) if output.status.success() => FirewallOutcome::Ensured {
            ports,
            profile,
            updated: exists,
        },
        Ok(output) => FirewallOutcome::Failed {
            reason: format!(
                "netsh 退出码 {}：{}",
                output.status.code().unwrap_or(-1),
                first_line(&output.stdout, &output.stderr)
            ),
            hint: format!(
                "以管理员身份运行一次，或手工执行：{}",
                manual_add_command(&ports, &profile)
            ),
        },
        Err(error) => FirewallOutcome::Failed {
            reason: format!("无法执行 netsh：{error}"),
            hint: format!(
                "以管理员身份运行一次，或手工执行：{}",
                manual_add_command(&ports, &profile)
            ),
        },
    }
}

/// 执行 `netsh`，隐藏控制台窗口（双击启动时不要闪黑框）。
#[cfg(windows)]
fn run_netsh(arguments: &[String]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("netsh")
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

#[cfg(windows)]
fn first_line(stdout: &[u8], stderr: &[u8]) -> String {
    let text = if stdout.is_empty() { stderr } else { stdout };
    let decoded = String::from_utf8_lossy(text);
    let line = decoded
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("（无输出）");
    line.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(http_port: u16, https_port: u16, https: bool) -> Config {
        let mut config: Config = toml::from_str(&format!(
            r#"
[server]
http_port = {http_port}
https_port = {https_port}
cert_path = "certs/elib-cert.pem"
key_path = "certs/elib-key.pem"

[data]
dir = "data"

[web]
admin_dir = "apps/admin-web/dist"
mobile_dir = "apps/mobile-web/dist"
"#
        ))
        .expect("测试配置解析失败");
        config.server.enable_https = https;
        config
    }

    #[test]
    fn ports_follow_configuration() {
        let both = allowed_ports(&config_with(8787, 8443, true));
        assert_eq!(ports_argument(&both), "8443,8787");
        assert_eq!(ports_argument(&both), "8443,8787");

        let http_only = allowed_ports(&config_with(8787, 8443, false));
        assert_eq!(ports_argument(&http_only), "8787");

        // 端口相同时去重。
        let duplicate = allowed_ports(&config_with(9000, 9000, true));
        assert_eq!(ports_argument(&duplicate), "9000");
    }

    #[test]
    fn builds_add_rule_arguments() {
        let args = netsh_arguments(false, "8787,8443", "any");
        assert_eq!(args[0], "advfirewall");
        assert_eq!(args[2], "add");
        assert!(args.contains(&"dir=in".to_string()));
        assert!(args.contains(&"action=allow".to_string()));
        assert!(args.contains(&"protocol=TCP".to_string()));
        assert!(args.contains(&"localport=8787,8443".to_string()));
        assert!(args.contains(&"profile=any".to_string()));
        assert!(args.iter().any(|arg| arg == &format!("name={RULE_NAME}")));
    }

    #[test]
    fn builds_set_rule_arguments_when_rule_exists() {
        let args = netsh_arguments(true, "8787", "private,domain");
        assert_eq!(args[2], "set");
        assert!(args.contains(&"localport=8787".to_string()));
        assert!(args.contains(&"profile=private,domain".to_string()));
        assert!(args.contains(&"enable=yes".to_string()));
        assert!(
            !args.contains(&"dir=in".to_string()),
            "更新时不必重复方向/动作"
        );
    }

    #[test]
    fn normalises_firewall_profiles() {
        assert_eq!(normalize_profile(" Private , Domain "), "private,domain");
        assert_eq!(normalize_profile("ANY"), "any");
        assert_eq!(normalize_profile(""), "any");
        assert_eq!(normalize_profile(" , "), "any");
    }

    #[test]
    fn manual_command_is_copy_paste_ready() {
        let command = manual_add_command("8787,8443", "any");
        assert!(command.starts_with("netsh advfirewall firewall add rule"));
        assert!(command.contains("name=\"Einsteinium Library\""));
        assert!(command.contains("localport=8787,8443"));
        assert!(command.contains("profile=any"));
    }

    #[test]
    fn config_defaults_keep_firewall_enabled() {
        let config = config_with(8787, 8443, true);
        assert!(config.server.manage_firewall);
        assert_eq!(normalize_profile(&config.server.firewall_profile), "any");
    }
}
