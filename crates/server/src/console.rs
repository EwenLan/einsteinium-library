//! Windows 控制台准备：UTF-8 代码页 + ANSI 转义支持。
//!
//! 双击启动时有两类"乱码"，根因不同：
//!
//! 1. **中文乱码**：程序（`println!` / `tracing`）写出的是 UTF-8 字节，而中文 Windows 的控制台
//!    默认代码页是 936（GBK），把 UTF-8 字节按 GBK 解释就成了乱码。从 PowerShell 7 启动时看着正常，
//!    是因为 pwsh 自己把子进程输出按 UTF-8 解码后重新渲染。
//!    解决办法：进程最早期 `SetConsoleOutputCP(65001)`，让控制台按 UTF-8 解释我们写的字节。
//!
//! 2. **ESC 序列被当文字打印**：`tracing` 默认给日志加 ANSI 颜色（`ESC[33m`…）。这类转义序列只有
//!    控制台开启 `ENABLE_VIRTUAL_TERMINAL_PROCESSING` 时才会被解释，否则会原样显示成
//!    `←[2m2026-…` 之类，看着也像乱码。新版 Windows 的新控制台默认已开启，但旧控制台/部分终端
//!    没有，所以这里主动开启；**开不起来就让调用方关掉 ANSI 颜色**，宁可没有颜色也不要脏输出。
//!
//! 为什么不需要在 exe 里加 `<activeCodePage>UTF-8</activeCodePage>` 清单：那条清单项只影响进程的
//! A-API 代码页（`GetACP()` 等）以及新控制台的初始代码页；本程序输出的字节由我们自己写、代码页由
//! `SetConsoleOutputCP` 显式切换，走的是同一条渲染路径，所以清单不会带来额外效果（且它要求
//! Windows 10 1903+）。
//!
//! 非 Windows 平台两个函数都是空操作，也不含任何 Windows 专有代码。

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;

const CP_UTF8: u32 = 65001;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

/// 启动时探测到的控制台状态（用于横幅里告诉用户"现在到底是什么状态"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConsoleState {
    /// 是否让日志带 ANSI 颜色。
    pub ansi: bool,
    /// 切换后的控制台输出代码页；`0` 表示没有控制台（stdout 被重定向）。
    pub code_page: u32,
    /// VT 转义处理是否可用。
    pub virtual_terminal: bool,
}

static STATE: OnceLock<ConsoleState> = OnceLock::new();

/// 是否需要切换代码页（抽出来便于测试，避免单测真的改动控制台状态）。
fn should_switch(current: u32) -> bool {
    current != 0 && current != CP_UTF8
}

/// 启动时调用一次：把控制台切到 UTF-8、尽量打开 VT 处理，并返回状态。
pub fn prepare() -> ConsoleState {
    let state = detect_and_fix();
    let _ = STATE.set(state);
    state
}

/// 读取 [`prepare`] 的结果（供横幅等后续代码使用）。
pub fn state() -> ConsoleState {
    STATE.get().copied().unwrap_or_default()
}

#[cfg(windows)]
fn detect_and_fix() -> ConsoleState {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleOutputCP(code_page: u32) -> i32;
        fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
        fn GetConsoleMode(handle: *mut core::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut core::ffi::c_void, mode: u32) -> i32;
    }

    // SAFETY: 都是无副作用的 Win32 查询/设置调用，句柄来自 GetStdHandle，参数是常量。
    let current = unsafe { GetConsoleOutputCP() };
    if current == 0 {
        // 没有控制台（重定向到文件/管道）：不需要处理，也不要开 ANSI，否则日志里会混进 ESC 序列。
        return ConsoleState::default();
    }

    let mut code_page = current;
    if should_switch(current) {
        // 失败也不影响运行，输出最多保持原来的乱码行为。
        if unsafe { SetConsoleOutputCP(CP_UTF8) } != 0 {
            code_page = CP_UTF8;
        }
    }

    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    let mut mode = 0u32;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return ConsoleState {
            ansi: false,
            code_page,
            virtual_terminal: false,
        };
    }
    let virtual_terminal = if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
        true
    } else {
        unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0 }
    };

    ConsoleState {
        ansi: virtual_terminal,
        code_page,
        virtual_terminal,
    }
}

#[cfg(not(windows))]
fn detect_and_fix() -> ConsoleState {
    // 其它平台的终端都是 UTF-8 且支持 ANSI，不需要任何处理。
    ConsoleState {
        ansi: true,
        code_page: 0,
        virtual_terminal: true,
    }
}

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

    #[test]
    fn default_state_means_no_console_no_ansi() {
        // 重定向场景：没有控制台 → 不开 ANSI，横幅也不会打印控制台状态行。
        let state = ConsoleState::default();
        assert!(!state.ansi);
        assert_eq!(state.code_page, 0);
    }
}
