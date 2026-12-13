use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use anyhow::Context;
use fs2::FileExt;

/// 进程级单实例锁：阻止两个 `elib-server serve` 同时调度/迁移。
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    pub fn acquire(data_dir: &str) -> anyhow::Result<Self> {
        let dir = Path::new(data_dir);
        std::fs::create_dir_all(dir)
            .with_context(|| format!("创建数据目录 {} 失败", dir.display()))?;
        let path = dir.join("elib.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("打开实例锁 {} 失败", path.display()))?;
        file.try_lock_exclusive().map_err(|error| {
            anyhow::anyhow!(
                "无法获取实例锁 {}：另一个 elib-server 可能正在运行（{error}）",
                path.display()
            )
        })?;
        Ok(Self { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("lock-{name}-{}-{stamp}", std::process::id()))
    }

    #[test]
    fn second_lock_is_rejected() {
        let dir = temp_dir("second");
        let first = InstanceLock::acquire(dir.to_str().expect("path")).expect("first");
        let second = InstanceLock::acquire(dir.to_str().expect("path"));
        assert!(second.is_err(), "第二个实例必须拿不到锁");
        drop(first);
        let _ = std::fs::remove_dir_all(dir);
    }
}
