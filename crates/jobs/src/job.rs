use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Job 的可见状态。当前版本没有租约/恢复，进程重启后 Job 直接消失。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobProgress {
    pub current: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobErrorView {
    pub code: String,
    pub message: String,
}

/// 客户端可见的 Job 快照；不包含 artifact 字节。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobView {
    pub id: String,
    pub kind: String,
    pub owner: String,
    pub state: JobState,
    pub progress: Option<JobProgress>,
    pub result: Option<Value>,
    pub error: Option<JobErrorView>,
    pub created_at: String,
    pub updated_at: String,
}

/// SSE 推送的单条状态事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobEvent {
    pub seq: u64,
    pub job_id: String,
    pub state: JobState,
    pub progress: Option<JobProgress>,
    pub result: Option<Value>,
    pub error: Option<JobErrorView>,
    pub occurred_at: String,
}
