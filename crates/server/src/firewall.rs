//! Windows 入站防火墙规则（仅 Windows 编译）。
//!
//! 手机要访问 `https://<IP>:8443/m/`，Windows 默认会拦截未放行的入站连接，表现为"手机一直转圈 /
//! 连接超时"，而本机浏览器却一切正常。
//!
//! 启动时（`[server].manage_firewall = true`，默认）确保存在一条允许该 TCP 端口的入站规则：
//! - 规则名固定为 [`RULE_NAME`]，便于在"高级安全 Windows Defender 防火墙"里识别或删除；
//! - 已存在则用 `set rule ... new` 刷新端口 / 配置文件（改了端口也能跟上），不存在才 `add rule`；
//! - 非 Windows 平台不编译任何相关代码，行为与之前完全一致。
//!
//! # 为什么这里没有任何提权逻辑
//!
//! release 版 exe 由 `build.rs` 嵌入 `requireAdministrator` 清单，**双击时系统就把进程提升为管理员**
//! （一个 UAC 窗口，程序自身从头就是管理员）。所以这里直接调用 `netsh` 即可：不需要运行期检测是否提权、
//! 不需要重新拉起自己，也不需要"提权子进程是否写成功"的校验——那套逻辑（nonce / 等待窗口 / 状态比对）
//! 已删除。debug 构建（`cargo run`、测试、打包自检）不带清单，万一没提权，`netsh` 会明确报错，
//! 这里只把原因与可复制的命令打出来，不影响服务启动。

use crate::config::Config;

/// 规则名：固定值，方便运维在防火墙界面里找到并删除。
pub const RULE_NAME: &str = "Einsteinium Library";

/// 防火墙规则处理结果（由 `main` 负责打印）。
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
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
    /// 上次已成功应用同样的端口/profile，且规则仍在——本次不做任何改动。
    AlreadyApplied { ports: String, profile: String },
    /// 写入失败（例如 debug 构建没提权、被组策略阻止）。
    Failed { reason: String, hint: String },
}

/// 记录"上次成功应用"的状态文件名（放在 `[data].dir` 下）。
///
/// 规则没变时直接跳过，省掉每次启动的 `netsh` 调用（也避免反复改写规则描述）。
const STATE_FILE: &str = "firewall-applied.txt";

/// 解析状态文件内容，判断是否与期望一致。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn applied_matches(recorded: Option<&str>, ports: &str, profile: &str) -> bool {
    let Some(recorded) = recorded else {
        return false;
    };
    let mut recorded_ports = None;
    let mut recorded_profile = None;
    for line in recorded.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("ports=") {
            recorded_ports = Some(value.trim());
        } else if let Some(value) = line.strip_prefix("profile=") {
            recorded_profile = Some(value.trim());
        }
    }
    recorded_ports == Some(ports) && recorded_profile == Some(profile)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn state_path(data_dir: &str) -> std::path::PathBuf {
    std::path::Path::new(data_dir).join(STATE_FILE)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn read_state(data_dir: &str) -> Option<String> {
    std::fs::read_to_string(state_path(data_dir)).ok()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn record_state(data_dir: &str, ports: &str, profile: &str) {
    let path = state_path(data_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::write(&path, format!("ports={ports}\nprofile={profile}\n")) {
        tracing::debug!(%error, path = %path.display(), "记录防火墙规则状态失败（只会导致下次再检查一次）");
    }
}

/// 单端口的实际端口号：HTTPS 生效时是 `https_port`，否则 `http_port`。
///
/// 注意用**实际是否启用 HTTPS**（证书可用）判断，而不是配置里的 `enable_https`：
/// 证书缺失时服务会退回 HTTP，这时放行 https_port 是错的。
pub fn web_port(config: &Config, https_enabled: bool) -> u16 {
    if https_enabled {
        config.server.https_port
    } else {
        config.server.http_port
    }
}

/// `8443` 形式。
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
    let description = "description=Einsteinium Library 局域网 HTTP/HTTPS 访问";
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
            description.into(),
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
            description.into(),
        ]
    }
}

/// 给运维手工执行的完整命令（自动写入失败时打印）。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn manual_add_command(ports: &str, profile: &str) -> String {
    format!(
        "netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow protocol=TCP \
         localport={ports} profile={profile} enable=yes"
    )
}

/// 确保入站规则存在；非 Windows 平台返回 [`FirewallOutcome::Unsupported`]，不执行任何命令。
#[cfg(not(windows))]
pub fn ensure(config: &Config, https_enabled: bool) -> FirewallOutcome {
    // 这里仍然算一次"如果执行会用的参数"，方便非 Windows 上排障与单测覆盖纯逻辑。
    let ports = ports_argument(&[web_port(config, https_enabled)]);
    let profile = normalize_profile(&config.server.firewall_profile);
    tracing::debug!(
        rule = RULE_NAME,
        %ports,
        %profile,
        "非 Windows 平台：不写入防火墙规则（仅 Windows 提供该能力）"
    );
    FirewallOutcome::Unsupported
}

/// 确保入站规则存在（Windows）。release 版由清单保证是管理员，这里直接执行 `netsh`。
#[cfg(windows)]
pub fn ensure(config: &Config, https_enabled: bool) -> FirewallOutcome {
    if !config.server.manage_firewall {
        return FirewallOutcome::Disabled;
    }

    let ports = ports_argument(&[web_port(config, https_enabled)]);
    let profile = normalize_profile(&config.server.firewall_profile);

    // 同名规则是否存在：用 `netsh show rule` 的退出码判断（找不到时退出码 1，与界面语言无关）。
    let exists = rule_exists();

    // 上次已经成功应用过同样的配置、且规则还在 → 什么都不做。
    if exists && applied_matches(read_state(&config.data.dir).as_deref(), &ports, &profile) {
        return FirewallOutcome::AlreadyApplied { ports, profile };
    }

    match run_netsh(&netsh_arguments(exists, &ports, &profile)) {
        Ok(output) if output.status.success() => {
            record_state(&config.data.dir, &ports, &profile);
            FirewallOutcome::Ensured {
                ports,
                profile,
                updated: exists,
            }
        }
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

/// 同名规则是否存在：用 `netsh show rule` 的退出码判断（找不到时退出码 1，与界面语言无关）。
///
/// 只解析退出码，不解析输出文本——`netsh` 的输出会随系统语言与控制台代码页本地化。
#[cfg(windows)]
fn rule_exists() -> bool {
    run_netsh(&[
        "advfirewall".into(),
        "firewall".into(),
        "show".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ])
    .map(|output| output.status.success())
    .unwrap_or(false)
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
        // 单端口模型：HTTPS 生效时只需要放行 https_port，否则放行 http_port。
        let config = config_with(8787, 8443, true);
        assert_eq!(ports_argument(&[web_port(&config, true)]), "8443");
        assert_eq!(ports_argument(&[web_port(&config, false)]), "8787");
    }

    #[test]
    fn builds_add_rule_arguments() {
        let args = netsh_arguments(false, "8443", "any");
        assert_eq!(args[0], "advfirewall");
        assert_eq!(args[2], "add");
        assert!(args.contains(&"dir=in".to_string()));
        assert!(args.contains(&"action=allow".to_string()));
        assert!(args.contains(&"protocol=TCP".to_string()));
        assert!(args.contains(&"localport=8443".to_string()));
        assert!(args.contains(&"profile=any".to_string()));
        assert!(args.iter().any(|arg| arg == &format!("name={RULE_NAME}")));
        assert!(args.iter().any(|arg| arg.starts_with("description=")));
    }

    #[test]
    fn builds_set_rule_arguments_when_rule_exists() {
        let args = netsh_arguments(true, "8443", "private,domain");
        assert_eq!(args[2], "set");
        assert!(args.contains(&"localport=8443".to_string()));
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
    fn applied_state_matches_only_when_ports_and_profile_are_unchanged() {
        let recorded = "ports=8443\nprofile=any\n";
        assert!(applied_matches(Some(recorded), "8443", "any"));
        assert!(
            !applied_matches(Some(recorded), "8787", "any"),
            "端口变了要重新写"
        );
        assert!(
            !applied_matches(Some(recorded), "8443", "private"),
            "profile 变了要重新写"
        );
        assert!(
            !applied_matches(None, "8443", "any"),
            "没有状态文件就检查一次"
        );
        assert!(!applied_matches(Some("ports=8443\n"), "8443", "any"));
        // 允许行首尾空白与 Windows 换行。
        assert!(applied_matches(
            Some(" ports=8443 \r\n profile=any \r\n"),
            "8443",
            "any"
        ));
    }

    #[test]
    fn records_and_reads_applied_state() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("firewall-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data_dir = dir.to_string_lossy().to_string();

        assert!(read_state(&data_dir).is_none());
        record_state(&data_dir, "8443", "any");
        let read_back = read_state(&data_dir).expect("状态文件应写入成功");
        assert!(applied_matches(Some(&read_back), "8443", "any"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_command_is_copy_paste_ready() {
        let command = manual_add_command("8443", "any");
        assert!(command.starts_with("netsh advfirewall firewall add rule"));
        assert!(command.contains("name=\"Einsteinium Library\""));
        assert!(command.contains("localport=8443"));
        assert!(command.contains("profile=any"));
    }

    #[test]
    fn config_defaults_keep_firewall_enabled() {
        let config = config_with(8787, 8443, true);
        assert!(config.server.manage_firewall);
        assert_eq!(normalize_profile(&config.server.firewall_profile), "any");
    }
}
