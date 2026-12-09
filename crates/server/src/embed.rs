//! 发行版运行期资源释放。
//!
//! 发行版把 `config.toml`、`certs/` 与两个前端 `dist/` 编进可执行文件（见 `build.rs`）。
//! 首次运行时它们被释放到“运行目录”（home），之后程序按普通仓库布局读取：
//!
//! ```text
//! <home>/config.toml
//! <home>/certs/elib-ca.crt ...
//! <home>/apps/admin-web/dist/...
//! <home>/apps/mobile-web/dist/...
//! <home>/data/elib.db                  （启动时创建）
//! ```
//!
//! 释放规则：**只写缺失文件，绝不覆盖已存在的文件**，这样运维修改过的配置、证书、
//! 前端资源都不会被升级覆盖；要恢复内置版本，删掉对应文件重新启动即可。

use std::path::{Component, Path, PathBuf};

mod generated {
    include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));
}

/// 内置资源清单：`(相对路径, 文件内容)`。
pub fn embedded_assets() -> &'static [(&'static str, &'static [u8])] {
    generated::ASSETS
}

/// 打包时使用的资源根目录（仅用于日志与排障）。
pub fn embedded_source_root() -> &'static str {
    generated::SOURCE_ROOT
}

/// 运行目录解析结果。
#[derive(Debug, Clone)]
pub struct RuntimeHome {
    pub dir: PathBuf,
    /// 本次释放出来的相对路径。
    pub extracted: Vec<String>,
    /// 是否因为可执行文件所在目录不可写而退回用户数据目录。
    pub used_fallback: bool,
}

/// 准备运行目录：解析路径、释放内置资源、必要时切换工作目录。
pub fn prepare() -> anyhow::Result<RuntimeHome> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| cwd.clone());
    let explicit = std::env::var_os("ELIB_HOME").map(PathBuf::from);

    let (dir, used_fallback) = resolve_home(explicit.as_deref(), &cwd, &exe_dir, is_writable);
    std::fs::create_dir_all(&dir)
        .map_err(|error| anyhow::anyhow!("创建运行目录 {} 失败: {error}", dir.display()))?;

    let extracted = extract_assets(embedded_assets(), &dir)?;
    if dir != cwd {
        // config.toml 里的 certs/、apps/、data 都是相对路径，统一切到运行目录下解析。
        std::env::set_current_dir(&dir)
            .map_err(|error| anyhow::anyhow!("切换到运行目录 {} 失败: {error}", dir.display()))?;
    }

    Ok(RuntimeHome {
        dir,
        extracted,
        used_fallback,
    })
}

/// 解析运行目录：
/// 1. `ELIB_HOME` 显式指定；
/// 2. 当前工作目录已有 `config.toml`（开发/运维就地运行）；
/// 3. 可执行文件所在目录（便携式运行）；
/// 4. 用户数据目录（可执行文件放在 Program Files 等只读位置时）。
fn resolve_home(
    explicit: Option<&Path>,
    cwd: &Path,
    exe_dir: &Path,
    writable: impl Fn(&Path) -> bool,
) -> (PathBuf, bool) {
    if let Some(path) = explicit {
        return (path.to_path_buf(), false);
    }
    if cwd.join("config.toml").is_file() {
        return (cwd.to_path_buf(), false);
    }
    if writable(exe_dir) {
        return (exe_dir.to_path_buf(), false);
    }
    (fallback_data_dir(), true)
}

fn fallback_data_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(base).join("EinsteiniumLibrary");
        }
    } else {
        if let Some(base) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
            return PathBuf::from(base).join("einsteinium-library");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("einsteinium-library");
        }
    }
    std::env::temp_dir().join("einsteinium-library")
}

/// 目录是否可写：真正建目录并写一个探针文件，避免把只读安装目录当运行目录。
fn is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".elib-write-probe");
    match std::fs::write(&probe, b"probe") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 释放资源到 `home`，返回实际写入的相对路径（已排序）。
pub fn extract_assets(
    assets: &[(&'static str, &'static [u8])],
    home: &Path,
) -> anyhow::Result<Vec<String>> {
    let mut written = Vec::new();
    for (relative, bytes) in assets {
        let Some(target) = safe_relative_path(relative) else {
            tracing::warn!(path = relative, "内置资源路径不合法，已跳过");
            continue;
        };
        let destination = home.join(&target);
        if destination.exists() {
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| anyhow::anyhow!("创建目录 {} 失败: {error}", parent.display()))?;
        }
        std::fs::write(&destination, bytes)
            .map_err(|error| anyhow::anyhow!("释放 {} 失败: {error}", destination.display()))?;
        if is_private_key(relative) {
            restrict_private_key(&destination);
        }
        written.push(relative.to_string());
    }
    written.sort();
    Ok(written)
}

fn is_private_key(relative: &str) -> bool {
    relative.ends_with(".key") || relative.ends_with("-key.pem")
}

/// 私钥释放后收到 0600（POSIX）；Windows 继承目录 ACL，与命令行工具行为一致。
#[cfg(unix)]
fn restrict_private_key(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    if let Ok(metadata) = std::fs::metadata(path) {
        let mut permissions = metadata.permissions();
        permissions.set_mode(0o600);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

#[cfg(not(unix))]
fn restrict_private_key(_path: &Path) {}

/// 只接受正常的相对路径，拒绝绝对路径与 `..`，避免内置清单被意外改写时写到目录外。
fn safe_relative_path(relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    if path.as_os_str().is_empty() || path.is_absolute() {
        return None;
    }
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => cleaned.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if cleaned.as_os_str().is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// 首次启动创建初始管理员账号（空库才生效），并把结果写到日志与终端。
pub async fn bootstrap_admin_if_needed(auth: &elib_app::AuthService) -> anyhow::Result<bool> {
    match auth.bootstrap_admin().await {
        Ok(Some(user)) => {
            tracing::warn!(
                username = %user.username,
                password = elib_app::BOOTSTRAP_ADMIN_PASSWORD,
                "首次启动：已创建初始管理员账号，请登录后立即修改密码"
            );
            println!();
            println!("  ── 首次启动：已创建初始管理员 ──");
            println!(
                "  用户名: {}   初始密码: {}",
                elib_app::BOOTSTRAP_ADMIN_USERNAME,
                elib_app::BOOTSTRAP_ADMIN_PASSWORD
            );
            println!("  请登录后立刻修改密码（顶栏账号菜单 → 修改密码）。");
            println!();
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(error) => Err(anyhow::anyhow!("创建初始管理员失败: {error}")),
    }
}

/// 把释放结果写入日志，便于排障。
pub fn report(home: &RuntimeHome) {
    tracing::info!(
        dir = %home.dir.display(),
        extracted = home.extracted.len(),
        fallback = home.used_fallback,
        embedded = embedded_assets().len(),
        source_root = embedded_source_root(),
        "运行目录就绪"
    );
    if home.extracted.is_empty() {
        return;
    }
    tracing::info!(
        files = %home.extracted.join(", "),
        "已释放内置资源（config.toml / certs / 前端静态资源）"
    );
    println!(
        "  已释放 {} 个内置文件到 {}",
        home.extracted.len(),
        home.dir.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        // 测试目录放在 target/ 下：不同环境（含沙箱）对系统临时目录的权限不一致。
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/elib-test-tmp");
        let dir = base.join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建临时目录失败");
        dir
    }

    #[test]
    fn extracts_only_missing_files_and_keeps_existing() {
        let home = temp_dir("extract");
        let assets: &[(&'static str, &'static [u8])] = &[
            ("config.toml", b"inner-config"),
            ("certs/elib-ca.crt", b"ca"),
            ("apps/admin-web/dist/index.html", b"<html>"),
        ];

        let first = extract_assets(assets, &home).expect("释放失败");
        assert_eq!(
            first,
            vec![
                "apps/admin-web/dist/index.html",
                "certs/elib-ca.crt",
                "config.toml"
            ]
        );
        assert_eq!(
            std::fs::read(home.join("config.toml")).unwrap(),
            b"inner-config"
        );
        assert!(home.join("apps/admin-web/dist/index.html").is_file());

        std::fs::write(home.join("config.toml"), b"operator-edited").unwrap();
        let second = extract_assets(assets, &home).expect("第二次释放失败");
        assert!(second.is_empty(), "已存在的文件不应被覆盖: {second:?}");
        assert_eq!(
            std::fs::read(home.join("config.toml")).unwrap(),
            b"operator-edited"
        );

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rejects_path_traversal_entries() {
        let home = temp_dir("traversal");
        let assets: &[(&'static str, &'static [u8])] = &[
            ("../escape.txt", b"bad"),
            ("/absolute.txt", b"bad"),
            ("ok/nested.txt", b"good"),
        ];

        let written = extract_assets(assets, &home).expect("释放失败");
        assert_eq!(written, vec!["ok/nested.txt"]);
        assert!(!home.join("escape.txt").exists());
        assert!(!home.parent().unwrap().join("escape.txt").exists());

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn resolves_home_in_expected_order() {
        let explicit = PathBuf::from("/tmp/elib-explicit");
        let cwd = PathBuf::from("/tmp/elib-cwd");
        let exe = PathBuf::from("/tmp/elib-exe");

        let (dir, fallback) = resolve_home(Some(&explicit), &cwd, &exe, |_| false);
        assert_eq!(dir, explicit, "ELIB_HOME 优先级最高");
        assert!(!fallback);

        let with_config = temp_dir("home-cwd");
        std::fs::write(with_config.join("config.toml"), b"[server]").unwrap();
        let (dir, fallback) = resolve_home(None, &with_config, &exe, |_| false);
        assert_eq!(dir, with_config, "工作目录有 config.toml 时就用工作目录");
        assert!(!fallback);

        let (dir, fallback) = resolve_home(None, &exe, &exe, |_| true);
        assert_eq!(dir, exe, "工作目录没有配置时退回可执行文件所在目录");
        assert!(!fallback);

        let (dir, fallback) = resolve_home(None, &exe, &exe, |_| false);
        assert!(fallback, "可执行文件目录只读时应退回用户数据目录");
        assert!(!dir.as_os_str().is_empty());

        let _ = std::fs::remove_dir_all(&with_config);
    }

    #[test]
    fn sanitizes_relative_paths() {
        assert_eq!(
            safe_relative_path("apps/admin-web/dist/index.html"),
            Some(PathBuf::from("apps/admin-web/dist/index.html"))
        );
        assert_eq!(
            safe_relative_path("./config.toml"),
            Some(PathBuf::from("config.toml"))
        );
        assert_eq!(safe_relative_path("../outside"), None);
        assert_eq!(safe_relative_path(""), None);
    }

    #[test]
    fn detects_private_key_files() {
        assert!(is_private_key("certs/elib-ca.key"));
        assert!(is_private_key("certs/elib-key.pem"));
        assert!(!is_private_key("certs/elib-ca.crt"));
        assert!(!is_private_key("apps/admin-web/dist/index.html"));
    }
}
