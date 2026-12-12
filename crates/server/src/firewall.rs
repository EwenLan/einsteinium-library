//! Windows 入站防火墙规则（仅 Windows 编译）。
//!
//! 手机要访问 `http://<IP>:8787` 与 `https://<IP>:8443`，Windows 默认会拦截未放行的入站连接，
//! 表现为"手机一直转圈 / 连接超时"，而本机浏览器却一切正常。
//!
//! 启动时（`[server].manage_firewall = true`，默认）确保存在一条允许这些 TCP 端口的入站规则：
//! - 规则名固定为 [`RULE_NAME`]，便于在"高级安全 Windows Defender 防火墙"里识别或删除；
//! - 已存在则用 `set rule ... new` 刷新端口 / 配置文件（改了端口也能跟上），不存在才 `add rule`；
//! - 非 Windows 平台不编译任何相关代码，行为与之前完全一致。
//!
//! # 提权（UAC）
//!
//! 写防火墙规则必须管理员。**不让整个服务以管理员身份运行**（它监听网络、解析请求、持有数据库），
//! 而是只在需要时用 `ShellExecuteW(..., "runas", ...)` 拉起一个**只做写规则**的提权子进程：
//!
//! 1. 先就地尝试一次（如果用户本来就是以管理员启动的，这里就成功，不会弹 UAC）；
//! 2. 失败则提权调用 `elib-server firewall-apply --ports ... --profile ... --nonce <随机串>`；
//! 3. 子进程把 `nonce` 写进规则描述，父进程轮询 `netsh show rule` 输出里是否出现该 nonce ——
//!    这样即使本次只是"更新已有规则且参数没变"，也能确认提权子进程确实执行成功了；
//! 4. 用户取消 UAC 或子进程失败时，退回"只警告 + 给出可复制命令"，不影响服务启动。
//!
//! `[server].firewall_prompt_uac = false` 可以完全关掉提权询问（只留提示）。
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
        /// true = 通过 UAC 提权子进程完成。
        elevated: bool,
    },
    /// 写入失败（用户取消 UAC、被组策略阻止等）。
    Failed { reason: String, hint: String },
    /// 已弹出 UAC 请求，结果由后台线程写日志（不阻塞服务启动）。
    #[cfg_attr(not(windows), allow(dead_code))]
    RequestedElevation { ports: String, profile: String },
    /// 上次已成功应用同样的端口/profile，且规则仍在——本次不做任何改动（不会弹 UAC）。
    AlreadyApplied { ports: String, profile: String },
}

/// 记录"上次成功应用"的状态文件名（放在 `[data].dir` 下）。
///
/// 改规则需要管理员，所以"每次都调 `set`"会导致每次启动都弹 UAC。这里在成功应用后记一笔，
/// 下次启动时若端口/profile 没变、规则也还在，就直接跳过，不再提权。由**未提权的父进程**写入，
/// 提权子进程不写任何文件。
const STATE_FILE: &str = "firewall-applied.txt";

/// 解析状态文件内容，判断是否与期望一致。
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

/// 解析 `--ports` 参数（提权子进程用）：逗号分隔的端口，去重排序，最多 8 个。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_ports(raw: &str) -> anyhow::Result<Vec<u16>> {
    let mut ports = Vec::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let port: u16 = item
            .parse()
            .map_err(|_| anyhow::anyhow!("端口不是 1–65535 的数字：{item}"))?;
        if port == 0 {
            anyhow::bail!("端口不能为 0");
        }
        ports.push(port);
    }
    ports.sort_unstable();
    ports.dedup();
    if ports.is_empty() {
        anyhow::bail!("至少需要一个端口");
    }
    if ports.len() > 8 {
        anyhow::bail!("端口过多（最多 8 个）：{raw}");
    }
    Ok(ports)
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
/// `nonce` 会被写进规则描述，让未提权的父进程也能确认"提权子进程确实改到了规则"。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn netsh_arguments(exists: bool, ports: &str, profile: &str, nonce: &str) -> Vec<String> {
    let name = format!("name={RULE_NAME}");
    let description = describe(nonce);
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
            format!("description={description}"),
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
            format!("description={description}"),
        ]
    }
}

/// 规则描述：带上本次的 nonce，便于父进程校验（也方便在防火墙界面认出这条规则）。
fn describe(nonce: &str) -> String {
    format!("Einsteinium Library 局域网 HTTP/HTTPS 访问 ({nonce})")
}

/// 生成一次性 nonce（8 位十六进制）。用 UUID v4 截断，避免额外依赖。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn new_nonce() -> String {
    let uuid = uuid::Uuid::new_v4().simple().to_string();
    uuid[..8].to_string()
}

/// 给运维手工执行的完整命令（提权失败时打印）。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn manual_add_command(ports: &str, profile: &str) -> String {
    format!(
        "netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow protocol=TCP \
         localport={ports} profile={profile} enable=yes"
    )
}

/// 提权子进程入口：只写规则，不做别的事（由父亲通过 UAC 调起）。
#[cfg(windows)]
pub fn apply(ports: &str, profile: &str, nonce: &str) -> anyhow::Result<()> {
    let ports = ports_argument(&parse_ports(ports)?);
    let profile = normalize_profile(profile);
    let exists = rule_exists();
    let output = run_netsh(&netsh_arguments(exists, &ports, &profile, nonce))?;
    if output.status.success() {
        Ok(())
    } else {
        anyhow::bail!(
            "netsh 退出码 {}：{}",
            output.status.code().unwrap_or(-1),
            first_line(&output.stdout, &output.stderr)
        )
    }
}

/// 非 Windows 上不存在提权子进程。
#[cfg(not(windows))]
pub fn apply(_ports: &str, _profile: &str, _nonce: &str) -> anyhow::Result<()> {
    anyhow::bail!("firewall-apply 仅支持 Windows")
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
    let exists = rule_exists();

    // 0) 上次已经成功应用过同样的配置、且规则还在 → 什么都不做（不会弹 UAC）。
    //    改规则需要管理员，若每次启动都调 `set` 就会每次弹窗，这里靠状态文件避免。
    if exists && applied_matches(read_state(&config.data.dir).as_deref(), &ports, &profile) {
        return FirewallOutcome::AlreadyApplied { ports, profile };
    }

    let nonce = new_nonce();

    // 1) 就地尝试：如果本进程已经是管理员，这次就成功，不会弹 UAC。
    match run_netsh(&netsh_arguments(exists, &ports, &profile, &nonce)) {
        Ok(output) if output.status.success() => {
            record_state(&config.data.dir, &ports, &profile);
            return FirewallOutcome::Ensured {
                ports,
                profile,
                updated: exists,
                elevated: false,
            };
        }
        Ok(output) => {
            if !config.server.firewall_prompt_uac {
                return FirewallOutcome::Failed {
                    reason: format!(
                        "netsh 退出码 {}：{}",
                        output.status.code().unwrap_or(-1),
                        first_line(&output.stdout, &output.stderr)
                    ),
                    hint: format!(
                        "以管理员身份运行一次，或手工执行：{}",
                        manual_add_command(&ports, &profile)
                    ),
                };
            }
        }
        Err(error) => {
            if !config.server.firewall_prompt_uac {
                return FirewallOutcome::Failed {
                    reason: format!("无法执行 netsh：{error}"),
                    hint: format!(
                        "以管理员身份运行一次，或手工执行：{}",
                        manual_add_command(&ports, &profile)
                    ),
                };
            }
        }
    }

    // 2) 需要管理员：在后台线程里拉起只写规则的提权子进程（会弹 UAC）。
    //
    //    这里不能同步等待：ShellExecuteW 会一直阻塞到用户点了 UAC 才返回。
    //    如果用户不在电脑前，同步等待会让整个服务起不来——那是比"手机连不上"更糟的失败模式。
    //    所以立即返回，由后台线程负责"请求提权 → 用 nonce 确认结果 → 打日志"。
    let arguments = format!("firewall-apply --ports {ports} --profile {profile} --nonce {nonce}");
    tracing::info!(
        %ports,
        %profile,
        "写防火墙规则需要管理员权限，正在请求 UAC 授权（请在弹窗中确认）"
    );

    let hint = manual_add_command(&ports, &profile);
    let background_nonce = nonce.clone();
    let background_ports = ports.clone();
    let background_profile = profile.clone();
    let background_data_dir = config.data.dir.clone();
    std::thread::spawn(move || match launch_elevated(&arguments) {
        Ok(()) => {
            if wait_for_nonce(&background_nonce, std::time::Duration::from_secs(8)) {
                record_state(&background_data_dir, &background_ports, &background_profile);
                tracing::info!(
                    rule = RULE_NAME,
                    "已通过 UAC 提权写入 Windows 入站防火墙规则"
                );
            } else {
                tracing::warn!(
                    hint = %hint,
                    "已请求管理员权限，但规则未在 8 秒内更新（可能被组策略阻止）；可以手工执行提示里的命令"
                );
            }
        }
        Err(message) => {
            tracing::warn!(
                %message,
                hint = %hint,
                "没有获得管理员权限，未能写入 Windows 入站防火墙规则；手机可能因此连不上"
            );
        }
    });

    FirewallOutcome::RequestedElevation { ports, profile }
}

/// 同名规则是否存在：用 `netsh show rule` 的退出码判断（找不到时退出码 1，与界面语言无关）。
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

/// 轮询 `show rule` 的输出，直到出现本次 nonce。
#[cfg(windows)]
fn wait_for_nonce(nonce: &str, timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Ok(output) = run_netsh(&[
            "advfirewall".into(),
            "firewall".into(),
            "show".into(),
            "rule".into(),
            format!("name={RULE_NAME}"),
            // 规则描述只在 verbose 输出里；不加 verbose 就永远看不到 nonce。
            "verbose".into(),
        ]) && contains_bytes(&output.stdout, nonce)
        {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

#[cfg(windows)]
fn contains_bytes(haystack: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// 以管理员身份重新启动本程序（只带 `firewall-apply` 参数），会弹出 UAC。
///
/// 返回 `Err` 表示"没有拿到提权"（用户点了取消），而不是子进程执行失败——
/// 后者的结果由 [`wait_for_nonce`] 负责确认。
#[cfg(windows)]
fn launch_elevated(arguments: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }

    const SW_HIDE: i32 = 0;
    // ShellExecute 的成功返回值是 > 32 的 HINSTANCE；≤ 32 是错误码（取消 UAC 常见为 5 / 1223）。
    const SHELL_EXECUTE_MIN_SUCCESS: isize = 32;

    let exe = std::env::current_exe().map_err(|error| format!("无法定位当前程序：{error}"))?;
    let wide = |text: &std::ffi::OsStr| -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    };
    let file = wide(exe.as_os_str());
    let verb = wide(std::ffi::OsStr::new("runas"));
    let parameters = wide(std::ffi::OsStr::new(arguments));

    // SAFETY: 所有指针都指向在本次调用期间保持存活的、以 NUL 结尾的宽字符串；
    // ShellExecuteW 是阻塞调用，返回后不再引用这些缓冲区。
    let result = unsafe {
        ShellExecuteW(
            core::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            core::ptr::null(),
            SW_HIDE,
        )
    };

    if result > SHELL_EXECUTE_MIN_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "未能获得管理员权限（ShellExecuteW 返回 {result}，通常是取消了 UAC 提示）"
        ))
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

        let http_only = allowed_ports(&config_with(8787, 8443, false));
        assert_eq!(ports_argument(&http_only), "8787");

        // 端口相同时去重。
        let duplicate = allowed_ports(&config_with(9000, 9000, true));
        assert_eq!(ports_argument(&duplicate), "9000");
    }

    #[test]
    fn parses_ports_argument() {
        assert_eq!(parse_ports("8787").unwrap(), vec![8787]);
        assert_eq!(parse_ports(" 8443 , 8787 ").unwrap(), vec![8443, 8787]);
        assert_eq!(parse_ports("8787,8787").unwrap(), vec![8787]);
        assert!(parse_ports("0").is_err());
        assert!(parse_ports("abc").is_err());
        assert!(parse_ports("").is_err());
        assert!(parse_ports("1,2,3,4,5,6,7,8,9").is_err());
    }

    #[test]
    fn builds_add_rule_arguments() {
        let args = netsh_arguments(false, "8787,8443", "any", "deadbeef");
        assert_eq!(args[0], "advfirewall");
        assert_eq!(args[2], "add");
        assert!(args.contains(&"dir=in".to_string()));
        assert!(args.contains(&"action=allow".to_string()));
        assert!(args.contains(&"protocol=TCP".to_string()));
        assert!(args.contains(&"localport=8787,8443".to_string()));
        assert!(args.contains(&"profile=any".to_string()));
        assert!(args.iter().any(|arg| arg == &format!("name={RULE_NAME}")));
        assert!(
            args.iter().any(|arg| arg.contains("deadbeef")),
            "描述里要带上 nonce，父进程才能校验提权子进程是否生效"
        );
    }

    #[test]
    fn builds_set_rule_arguments_when_rule_exists() {
        let args = netsh_arguments(true, "8787", "private,domain", "cafebabe");
        assert_eq!(args[2], "set");
        assert!(args.contains(&"localport=8787".to_string()));
        assert!(args.contains(&"profile=private,domain".to_string()));
        assert!(args.contains(&"enable=yes".to_string()));
        assert!(
            args.iter().any(|arg| arg.contains("cafebabe")),
            "更新已有规则时也要刷新描述里的 nonce"
        );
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
    fn nonce_is_short_and_unique() {
        let first = new_nonce();
        let second = new_nonce();
        assert_eq!(first.len(), 8);
        assert!(first.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn applied_state_matches_only_when_ports_and_profile_are_unchanged() {
        let recorded = "ports=8443,8787\nprofile=any\n";
        assert!(applied_matches(Some(recorded), "8443,8787", "any"));
        assert!(
            !applied_matches(Some(recorded), "9000,8787", "any"),
            "端口变了要重新写"
        );
        assert!(
            !applied_matches(Some(recorded), "8443,8787", "private"),
            "profile 变了要重新写"
        );
        assert!(
            !applied_matches(None, "8443,8787", "any"),
            "没有状态文件就检查一次"
        );
        assert!(!applied_matches(
            Some("ports=8443,8787\n"),
            "8443,8787",
            "any"
        ));
        // 允许行首尾空白与 Windows 换行。
        assert!(applied_matches(
            Some(" ports=8443,8787 \r\n profile=any \r\n"),
            "8443,8787",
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
        record_state(&data_dir, "8443,8787", "any");
        let read_back = read_state(&data_dir).expect("状态文件应写入成功");
        assert!(applied_matches(Some(&read_back), "8443,8787", "any"));

        let _ = std::fs::remove_dir_all(&dir);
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
        assert!(config.server.firewall_prompt_uac);
        assert_eq!(normalize_profile(&config.server.firewall_profile), "any");
    }
}
