use async_trait::async_trait;
use serde_json::Value;
use thiserror::Error;

use crate::{Artifact, JobEvent, JobView};
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct JobSubmission {
    pub kind: String,
    pub owner: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobStats {
    pub queued: usize,
    pub running: usize,
    pub completed_cached: usize,
}

#[derive(Debug)]
pub struct JobSubscription {
    pub snapshot: JobView,
    pub replay: Vec<JobEvent>,
    pub receiver: tokio::sync::broadcast::Receiver<JobEvent>,
}

#[derive(Debug, Error)]
pub enum JobClientError {
    #[error("Job 不存在或已随重启丢失")]
    NotFound,
    #[error("任务队列已满，请稍后重试")]
    QueueFull,
    #[error("不支持的任务类型: {0}")]
    UnsupportedKind(String),
    #[error("任务参数非法: {0}")]
    Invalid(String),
    #[error("任务服务不可用")]
    Unavailable,
    #[error("Immediate 命令失败 {code}: {message}")]
    Immediate { code: String, message: String },
}

#[async_trait]
pub trait JobService: Send + Sync {
    async fn submit(&self, submission: JobSubmission) -> Result<JobView, JobClientError>;
    async fn get(&self, id: &str) -> Result<Option<JobView>, JobClientError>;
    async fn cancel(&self, id: &str) -> Result<JobView, JobClientError>;
    async fn subscribe(
        &self,
        id: &str,
        last_event_id: Option<u64>,
    ) -> Result<JobSubscription, JobClientError>;
    async fn artifact(&self, id: &str) -> Result<Option<Artifact>, JobClientError>;
    async fn execute_immediate(
        &self,
        kind: &str,
        owner: &str,
        payload: Value,
    ) -> Result<Value, JobClientError>;
    fn kinds(&self) -> Vec<&'static str>;
    async fn stats(&self) -> Result<JobStats, JobClientError>;
}

/// 只读就绪探针；用于 /api/v1/ready。
#[async_trait]
pub trait Readiness: Send + Sync {
    async fn check(&self) -> Result<(), String>;
}
