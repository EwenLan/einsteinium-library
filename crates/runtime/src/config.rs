use serde::Deserialize;

const DEFAULT_WORKER_THREADS: usize = 4;
const DEFAULT_BLOCKING_THREADS: usize = 8;
const DEFAULT_IMMEDIATE_WORKERS: usize = 2;
const DEFAULT_IMMEDIATE_MAX_INFLIGHT: usize = 4;
const DEFAULT_BATCH_WORKERS: usize = 1;
const DEFAULT_MAINTENANCE_WORKERS: usize = 1;
const DEFAULT_JOB_QUEUE_CAPACITY: usize = 512;
const DEFAULT_COMPLETED_JOB_LIMIT: usize = 128;
const DEFAULT_SSE_MAX_CONNECTIONS: usize = 64;
const DEFAULT_EXPORT_MAX_PENDING: usize = 32;
const DEFAULT_EXPORT_PER_USER_PENDING: usize = 2;
const DEFAULT_SHUTDOWN_GRACE_SECONDS: usize = 30;

#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeConfig {
    #[serde(default = "default_worker_threads")]
    pub worker_threads: usize,
    #[serde(default = "default_blocking_threads")]
    pub blocking_threads: usize,
    #[serde(default = "default_immediate_workers")]
    pub immediate_workers: usize,
    #[serde(default = "default_immediate_max_inflight")]
    pub immediate_max_inflight: usize,
    #[serde(default = "default_batch_workers")]
    pub batch_workers: usize,
    #[serde(default = "default_maintenance_workers")]
    pub maintenance_workers: usize,
    #[serde(default = "default_job_queue_capacity")]
    pub job_queue_capacity: usize,
    #[serde(default = "default_completed_job_limit")]
    pub completed_job_limit: usize,
    #[serde(default = "default_sse_max_connections")]
    pub sse_max_connections: usize,
    #[serde(default = "default_export_max_pending")]
    pub export_max_pending: usize,
    #[serde(default = "default_export_per_user_pending")]
    pub export_per_user_pending: usize,
    #[serde(default = "default_shutdown_grace_seconds")]
    pub shutdown_grace_seconds: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            worker_threads: DEFAULT_WORKER_THREADS,
            blocking_threads: DEFAULT_BLOCKING_THREADS,
            immediate_workers: DEFAULT_IMMEDIATE_WORKERS,
            immediate_max_inflight: DEFAULT_IMMEDIATE_MAX_INFLIGHT,
            batch_workers: DEFAULT_BATCH_WORKERS,
            maintenance_workers: DEFAULT_MAINTENANCE_WORKERS,
            job_queue_capacity: DEFAULT_JOB_QUEUE_CAPACITY,
            completed_job_limit: DEFAULT_COMPLETED_JOB_LIMIT,
            sse_max_connections: DEFAULT_SSE_MAX_CONNECTIONS,
            export_max_pending: DEFAULT_EXPORT_MAX_PENDING,
            export_per_user_pending: DEFAULT_EXPORT_PER_USER_PENDING,
            shutdown_grace_seconds: DEFAULT_SHUTDOWN_GRACE_SECONDS,
        }
    }
}

impl RuntimeConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.worker_threads == 0 {
            return Err("runtime.worker_threads 必须大于 0");
        }
        if self.blocking_threads == 0 {
            return Err("runtime.blocking_threads 必须大于 0");
        }
        if self.immediate_workers == 0 {
            return Err("runtime.immediate_workers 必须大于 0");
        }
        if self.immediate_max_inflight < self.immediate_workers {
            return Err("runtime.immediate_max_inflight 不能小于 immediate_workers");
        }
        if self.batch_workers == 0 || self.maintenance_workers == 0 {
            return Err("Durable Worker 数必须大于 0");
        }
        if self.job_queue_capacity == 0
            || self.completed_job_limit == 0
            || self.sse_max_connections == 0
            || self.export_max_pending == 0
            || self.export_per_user_pending == 0
        {
            return Err("runtime 队列/完成记录/SSE 连接上限必须大于 0");
        }
        Ok(())
    }
}

fn default_worker_threads() -> usize {
    DEFAULT_WORKER_THREADS
}
fn default_blocking_threads() -> usize {
    DEFAULT_BLOCKING_THREADS
}
fn default_immediate_workers() -> usize {
    DEFAULT_IMMEDIATE_WORKERS
}
fn default_immediate_max_inflight() -> usize {
    DEFAULT_IMMEDIATE_MAX_INFLIGHT
}
fn default_batch_workers() -> usize {
    DEFAULT_BATCH_WORKERS
}
fn default_maintenance_workers() -> usize {
    DEFAULT_MAINTENANCE_WORKERS
}
fn default_job_queue_capacity() -> usize {
    DEFAULT_JOB_QUEUE_CAPACITY
}
fn default_completed_job_limit() -> usize {
    DEFAULT_COMPLETED_JOB_LIMIT
}
fn default_sse_max_connections() -> usize {
    DEFAULT_SSE_MAX_CONNECTIONS
}
fn default_shutdown_grace_seconds() -> usize {
    DEFAULT_SHUTDOWN_GRACE_SECONDS
}

fn default_export_max_pending() -> usize {
    DEFAULT_EXPORT_MAX_PENDING
}
fn default_export_per_user_pending() -> usize {
    DEFAULT_EXPORT_PER_USER_PENDING
}
