use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::{AgentDescriptor, JobProgress};

/// 二进制产物只存在内存；进程重启后丢失。
#[derive(Debug, Clone)]
pub struct Artifact {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct EffectOutput {
    pub result: Option<Value>,
    pub artifact: Option<Artifact>,
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("可重试错误: {0}")]
    Retryable(String),
    #[error("不可重试错误: {0}")]
    Terminal(String),
    #[error("业务错误 {code}: {message}")]
    Business { code: String, message: String },
}

pub trait ProgressReporter: Send + Sync {
    fn report(&self, progress: JobProgress);
}

#[derive(Clone)]
pub struct EffectContext {
    pub job_id: String,
    pub owner: String,
    pub payload: Value,
    pub progress: Arc<dyn ProgressReporter>,
}

/// 业务只实现 effect；FSM 转移由平台按 descriptor 表执行。
#[async_trait]
pub trait Agent: Send + Sync {
    fn descriptor(&self) -> &AgentDescriptor;

    async fn execute_effect(
        &self,
        context: &EffectContext,
        effect: &str,
        payload: &Value,
    ) -> Result<EffectOutput, AgentError>;
}
