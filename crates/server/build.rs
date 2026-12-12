//! 把 `config.toml` 与两个前端 `dist/` 编进可执行文件。
//!
//! 证书**不再内嵌**：程序启动时按 `[tls]` 配置生成（`crate::certgen`），
//! 这样每台机器有自己的私钥，也不会把打包机器的局域网 IP 固化进发布物。
//!
//! 普通开发构建如果前端尚未构建，对应条目会被跳过，编译仍然成功。
//! 资源根目录默认为仓库根（本 crate 的上两级），可用环境变量 `ELIB_EMBED_ROOT` 覆盖。

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ELIB_EMBED_ROOT");
    embed_admin_manifest();
    let root = resolve_root();
    let entries = collect_entries(&root);
    write_source(&root, &entries);
    watch_assets(&root);
}

fn resolve_root() -> PathBuf {
    let manifest_dir = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR 由 cargo 提供"),
    );
    let root = match std::env::var_os("ELIB_EMBED_ROOT") {
        Some(value) => {
            let path = PathBuf::from(value);
            if !path.is_dir() {
                panic!("ELIB_EMBED_ROOT 不是目录: {}", path.display());
            }
            path
        }
        None => manifest_dir.join("..").join(".."),
    };
    root.canonicalize().unwrap_or(root)
}

fn collect_entries(root: &Path) -> Vec<(String, PathBuf)> {
    let mut entries = Vec::new();
    collect_file(&root.join("config.toml"), "config.toml", &mut entries);
    collect_dir(
        &root.join("apps/admin-web/dist"),
        "apps/admin-web/dist",
        &mut entries,
    );
    collect_dir(
        &root.join("apps/mobile-web/dist"),
        "apps/mobile-web/dist",
        &mut entries,
    );
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn write_source(root: &Path, entries: &[(String, PathBuf)]) {
    let mut source = String::new();
    source.push_str("// 由 crates/server/build.rs 生成，请勿手工编辑。\n");
    source.push_str(&format!(
        "pub const SOURCE_ROOT: &str = {:?};\n",
        root.to_string_lossy()
    ));
    source.push_str("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for (relative, absolute) in entries {
        source.push_str(&format!(
            "    ({:?}, include_bytes!({:?})),\n",
            relative,
            absolute.to_string_lossy()
        ));
    }
    source.push_str("];\n");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR 由 cargo 提供"));
    let target = out_dir.join("embedded_assets.rs");
    std::fs::write(&target, source).expect("写入 embedded_assets.rs 失败");
}

fn watch_assets(root: &Path) {
    for watched in ["config.toml", "apps/admin-web/dist", "apps/mobile-web/dist"] {
        println!("cargo:rerun-if-changed={}", root.join(watched).display());
    }
}

/// release 版 exe 嵌入 `requireAdministrator` 清单：双击即由系统提权（一个 UAC 窗口），
/// 程序自身从头就是管理员，写防火墙规则不再需要运行期检测/二次启动。
///
/// 只在 release + MSVC 目标上启用：debug 构建（`cargo run` / 测试 / 打包自检）保持 asInvoker，
/// 否则开发与自动化都会被 UAC 卡住。
fn embed_admin_manifest() {
    let profile = std::env::var("PROFILE").unwrap_or_default();
    let target = std::env::var("TARGET").unwrap_or_default();
    if profile != "release" || !target.ends_with("windows-msvc") {
        return;
    }
    // 由链接器直接生成并嵌入 UAC 清单，省掉单独的 .manifest 文件与 mt.exe。
    // 注意：不能带空格（link.exe 会把 `uiAccess='false'` 当成另一个输入文件），
    // 只给 level，uiAccess 默认就是 false。
    println!("cargo:rustc-link-arg=/MANIFESTUAC:level='requireAdministrator'");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
}

fn collect_file(path: &Path, relative: &str, entries: &mut Vec<(String, PathBuf)>) {
    if path.is_file() {
        entries.push((relative.to_string(), path.to_path_buf()));
    }
}

fn collect_dir(dir: &Path, relative_prefix: &str, entries: &mut Vec<(String, PathBuf)>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = read_dir
        .filter_map(|item| item.ok())
        .map(|e| e.path())
        .collect();
    children.sort();
    for child in children {
        let name = child
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let relative = format!("{relative_prefix}/{name}");
        if child.is_dir() {
            collect_dir(&child, &relative, entries);
        } else if child.is_file() {
            entries.push((relative, child));
        }
    }
}
