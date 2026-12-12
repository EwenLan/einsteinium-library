//! Windows 控制台编码：双击启动时把代码页切到 UTF-8。
//!
//! 程序（`println!` / `tracing`）写出的是 UTF-8 字节，而中文 Windows 的控制台默认代码页是
//! 936（GBK）。双击 exe 时 stdout 直接连到控制台，936 会把这些字节当 GBK 解释 → 中文乱码。
//! 从 PowerShell 7 启动时看着正常，是因为 pwsh 自己把子进程输出按 UTF-8 解码后重新渲染。
//!
//! 所以在进程启动最早期调用 `SetConsoleOutputCP(65001)`，让控制台按 UTF-8 解释我们写的字节。
//! - stdout 被重定向（文件/管道）时 `GetConsoleOutputCP()` 返回 0，这里什么都不做；
//! - 非 Windows 平台该函数是空操作，也不含任何 Windows 专有代码。
//!
//! 副作用：如果程序被启动在一个共享的控制台窗口里（例如在别人的终端里跑），该窗口的代码页
//! 也会变成 65001。这与 `chcp 65001` 等价，对现代终端无副作用；PowerShell 7 本身就是 UTF-8。

const CP_UTF8: u32 = 65001;

/// 是否需要切换（抽出来便于测试，避免单测真的改动控制台状态）。
fn should_switch(current: u32) -> bool {
    current != 0 && current != CP_UTF8
}

/// 把当前控制台输出代码页切到 UTF-8（仅 Windows，且仅在确实连着控制台时）。
#[cfg(windows)]
pub fn use_utf8_output() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleOutputCP(code_page: u32) -> i32;
    }

    // SAFETY: 两个函数都是无副作用的 Win32 查询/设置调用，参数是常量代码页。
    let current = unsafe { GetConsoleOutputCP() };
    if should_switch(current) {
        // 失败（例如极少数受限环境）不影响运行，输出最多保持原来的乱码行为。
        let _ = unsafe { SetConsoleOutputCP(CP_UTF8) };
    }
}

/// 非 Windows 平台无需处理。
#[cfg(not(windows))]
pub fn use_utf8_output() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_switches_when_a_console_uses_a_legacy_code_page() {
        assert!(
            should_switch(936),
            "中文 Windows 控制台默认 936，需要切到 UTF-8"
        );
        assert!(should_switch(437), "英文 OEM 代码页同样需要切换");
        assert!(!should_switch(CP_UTF8), "已经是 UTF-8 就不用动");
        assert!(!should_switch(0), "没有控制台（重定向）时不能切换");
    }
}
