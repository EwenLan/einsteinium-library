//! 固定并发、内存 JobScheduler、Immediate/Durable Agent 运行时。
//!
//! 当前版本不做 Job 持久化；进程重启后未完成任务丢失。

mod blocking;
mod config;
mod platform;
mod service;
mod worker;

pub use blocking::{BlockingError, BlockingPool};
pub use config::RuntimeConfig;
pub use platform::{AgentPlatform, ImmediateOutput, PlatformError};

#[cfg(test)]
mod platform_tests;
