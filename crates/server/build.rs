//! 把 `config.toml`、`certs/` 与两个前端 `dist/` 编进可执行文件。
//!
//! 打包发行版时（`scripts/publish.ps1`）先构建前端、再生成证书，然后编译本 crate，
//! 因此这三类资源会以当前磁盘内容为准嵌入。普通开发构建如果资源尚未生成，
//! 对应条目会被跳过，编译仍然成功（只是发行版里没有内置资源）。
//!
//! 资源根目录默认为仓库根（本 crate 的上两级），可用环境变量 `ELIB_EMBED_ROOT` 覆盖。

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ELIB_EMBED_ROOT");

    let manifest_dir = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR 由 cargo 提供"),
    );
    let root = match std::env::var_os("ELIB_EMBED_ROOT") {
        Some(value) => {
            let path = PathBuf::from(value);
            // 打包脚本显式指定资源根时，路径写错会静默产出“没资源”的 exe，这里直接失败。
            if !path.is_dir() {
                panic!("ELIB_EMBED_ROOT 不是目录: {}", path.display());
            }
            path
        }
        None => manifest_dir.join("..").join(".."),
    };
    let root = root.canonicalize().unwrap_or(root);

    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    collect_file(&root.join("config.toml"), "config.toml", &mut entries);
    collect_dir(&root.join("certs"), "certs", &mut entries);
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

    let mut source = String::new();
    source.push_str("// 由 crates/server/build.rs 生成，请勿手工编辑。\n");
    source.push_str(&format!(
        "pub const SOURCE_ROOT: &str = {:?};\n",
        root.to_string_lossy()
    ));
    source.push_str("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for (relative, absolute) in &entries {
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

    // 让资源变动能触发重编：目录监听对内部文件递归生效。
    for watched in [
        "config.toml",
        "certs",
        "apps/admin-web/dist",
        "apps/mobile-web/dist",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(watched).display());
    }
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
        } else if child.is_file() && !should_skip(&relative) {
            entries.push((relative, child));
        }
    }
}

/// `san.cnf` 只是生成证书时的可读记录，`*.csr` / `*.srl` 是 openssl 中间产物，
/// 都不属于运行期需要的资源。
fn should_skip(relative: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    name == "san.cnf" || name.ends_with(".csr") || name.ends_with(".srl")
}
