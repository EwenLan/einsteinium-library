use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::sync::Arc;

use chrono::Utc;
use elib_jobs::{
    Agent, AgentRegistry, Artifact, ExecutionClass, ExecutionMode, JobClientError, JobErrorView,
    JobEvent, JobProgress, JobState, JobSubmission, JobSubscription, JobView, ProgressReporter,
};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::{Mutex, Notify, broadcast, watch};

use crate::{RuntimeConfig, worker};

const EVENT_CHANNEL_CAPACITY: usize = 1024;
const EVENT_HISTORY_PER_JOB: usize = 256;
const EXPORT_KIND: &str = "export_catalog";

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("运行时配置非法: {0}")]
    Config(&'static str),
    #[error("Agent 注册失败: {0}")]
    Registry(#[from] elib_jobs::RegistryError),
}

pub struct AgentPlatform {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) registry: Arc<AgentRegistry>,
    pub(crate) config: RuntimeConfig,
    pub(crate) state: Mutex<SchedulerState>,
    pub(crate) notify: Notify,
    pub(crate) events: broadcast::Sender<JobEvent>,
    pub(crate) artifacts: Mutex<HashMap<String, Artifact>>,
    pub(crate) history: Mutex<HashMap<String, VecDeque<JobEvent>>>,
    pub(crate) shutdown: watch::Sender<bool>,
}

pub(crate) struct SchedulerState {
    pub(crate) jobs: HashMap<String, JobRecord>,
    pub(crate) queues: HashMap<ExecutionClass, BinaryHeap<QueuedJob>>,
    pub(crate) queued_total: usize,
    pub(crate) completed: VecDeque<String>,
    pub(crate) event_seq: u64,
}

#[derive(Clone)]
pub(crate) struct JobRecord {
    pub(crate) view: JobView,
    pub(crate) payload: Value,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct QueuedJob {
    pub(crate) job_id: String,
    priority: u8,
    sequence: u64,
}

impl Ord for QueuedJob {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .priority
            .cmp(&self.priority)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

impl PartialOrd for QueuedJob {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) struct AgentRunOutput {
    pub(crate) artifact: Option<Artifact>,
    pub(crate) result: Option<Value>,
}

/// Immediate 执行结果；当前不产生 Job。
#[derive(Debug)]
pub struct ImmediateOutput {
    pub result: Option<Value>,
    pub artifact: Option<Artifact>,
}

impl AgentPlatform {
    pub async fn start(
        config: RuntimeConfig,
        agents: Vec<Arc<dyn Agent>>,
    ) -> Result<Arc<Self>, PlatformError> {
        config.validate().map_err(PlatformError::Config)?;
        let registry = Arc::new(AgentRegistry::build(agents)?);
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (shutdown, _) = watch::channel(false);
        let platform = Arc::new(Self {
            inner: Arc::new(Inner {
                registry,
                config,
                state: Mutex::new(SchedulerState {
                    jobs: HashMap::new(),
                    queues: HashMap::new(),
                    queued_total: 0,
                    completed: VecDeque::new(),
                    event_seq: 0,
                }),
                notify: Notify::new(),
                events,
                artifacts: Mutex::new(HashMap::new()),
                history: Mutex::new(HashMap::new()),
                shutdown,
            }),
        });
        platform.spawn_workers();
        Ok(platform)
    }

    pub async fn submit(&self, submission: JobSubmission) -> Result<JobView, JobClientError> {
        let agent = self
            .inner
            .registry
            .get(&submission.kind)
            .ok_or_else(|| JobClientError::UnsupportedKind(submission.kind.clone()))?;
        let descriptor = agent.descriptor();
        if descriptor.mode != ExecutionMode::Durable {
            return Err(JobClientError::Invalid(
                "Immediate Agent 不能提交为 Job".to_string(),
            ));
        }
        {
            let state = self.inner.state.lock().await;
            if state.queued_total >= self.inner.config.job_queue_capacity {
                return Err(JobClientError::QueueFull);
            }
            if submission.kind == EXPORT_KIND {
                let pending = state
                    .jobs
                    .values()
                    .filter(|record| {
                        record.view.kind == EXPORT_KIND && !record.view.state.is_terminal()
                    })
                    .count();
                let pending_user = state
                    .jobs
                    .values()
                    .filter(|record| {
                        record.view.kind == EXPORT_KIND
                            && record.view.owner == submission.owner
                            && !record.view.state.is_terminal()
                    })
                    .count();
                if pending >= self.inner.config.export_max_pending
                    || pending_user >= self.inner.config.export_per_user_pending
                {
                    return Err(JobClientError::QueueFull);
                }
            }
        }

        let id = uuid::Uuid::now_v7().to_string();
        let now = Utc::now().to_rfc3339();
        let view = JobView {
            id: id.clone(),
            kind: submission.kind.clone(),
            owner: submission.owner,
            state: JobState::Queued,
            progress: None,
            result: None,
            error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let class = descriptor.class;
        let priority = descriptor.priority.rank();
        {
            let mut state = self.inner.state.lock().await;
            let sequence = state.event_seq;
            state.jobs.insert(
                id.clone(),
                JobRecord {
                    view: view.clone(),
                    payload: submission.payload,
                },
            );
            state.queues.entry(class).or_default().push(QueuedJob {
                job_id: id.clone(),
                priority,
                sequence,
            });
            state.queued_total += 1;
        }
        self.publish_view(&id).await;
        self.inner.notify.notify_waiters();
        Ok(view)
    }

    pub async fn execute_immediate(
        &self,
        kind: &str,
        owner: &str,
        payload: Value,
    ) -> Result<ImmediateOutput, JobClientError> {
        let agent = self
            .inner
            .registry
            .get(kind)
            .ok_or_else(|| JobClientError::UnsupportedKind(kind.to_string()))?;
        if agent.descriptor().mode != ExecutionMode::Immediate {
            return Err(JobClientError::Invalid(
                "Durable Agent 不能走 Immediate 通道".to_string(),
            ));
        }
        let output = self
            .run_agent_effects(agent, "immediate", owner, &payload, None)
            .await?;
        Ok(ImmediateOutput {
            result: output.result,
            artifact: output.artifact,
        })
    }

    pub async fn get(&self, id: &str) -> Result<Option<JobView>, JobClientError> {
        Ok(self
            .inner
            .state
            .lock()
            .await
            .jobs
            .get(id)
            .map(|record| record.view.clone()))
    }

    pub async fn cancel(&self, id: &str) -> Result<JobView, JobClientError> {
        let view = {
            let mut state = self.inner.state.lock().await;
            let Some(record) = state.jobs.get_mut(id) else {
                return Err(JobClientError::NotFound);
            };
            if !record.view.state.is_terminal() {
                record.view.state = JobState::Cancelled;
                record.view.updated_at = Utc::now().to_rfc3339();
            }
            record.view.clone()
        };
        self.publish_view(id).await;
        Ok(view)
    }

    pub async fn subscribe(
        &self,
        id: &str,
        last_event_id: Option<u64>,
    ) -> Result<JobSubscription, JobClientError> {
        let receiver = self.inner.events.subscribe();
        let snapshot = self.get(id).await?.ok_or(JobClientError::NotFound)?;
        let replay = {
            let history = self.inner.history.lock().await;
            history
                .get(id)
                .map(|events| {
                    events
                        .iter()
                        .filter(|event| last_event_id.is_none_or(|last| event.seq > last))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(JobSubscription {
            snapshot,
            replay,
            receiver,
        })
    }

    pub async fn artifact(&self, id: &str) -> Result<Option<Artifact>, JobClientError> {
        Ok(self.inner.artifacts.lock().await.get(id).cloned())
    }

    pub fn kinds(&self) -> Vec<&'static str> {
        self.inner.registry.kinds()
    }

    pub async fn stats(&self) -> elib_jobs::JobStats {
        let state = self.inner.state.lock().await;
        let queued = state
            .jobs
            .values()
            .filter(|record| record.view.state == JobState::Queued)
            .count();
        let running = state
            .jobs
            .values()
            .filter(|record| record.view.state == JobState::Running)
            .count();
        elib_jobs::JobStats {
            queued,
            running,
            completed_cached: state.completed.len(),
        }
    }

    pub(crate) async fn mark_running(&self, id: &str) {
        let mut state = self.inner.state.lock().await;
        if let Some(record) = state.jobs.get_mut(id)
            && !record.view.state.is_terminal()
        {
            record.view.state = JobState::Running;
            record.view.updated_at = Utc::now().to_rfc3339();
        }
    }

    pub(crate) async fn mark_succeeded(&self, id: &str, result: Option<Value>) {
        let mut state = self.inner.state.lock().await;
        if let Some(record) = state.jobs.get_mut(id)
            && !record.view.state.is_terminal()
        {
            record.view.state = JobState::Succeeded;
            record.view.progress = None;
            record.view.result = result;
            record.view.updated_at = Utc::now().to_rfc3339();
        }
    }

    pub(crate) async fn mark_failed(&self, id: &str, message: String) {
        let mut state = self.inner.state.lock().await;
        if let Some(record) = state.jobs.get_mut(id)
            && !record.view.state.is_terminal()
        {
            record.view.state = JobState::Failed;
            record.view.error = Some(JobErrorView {
                code: "JOB_FAILED".to_string(),
                message: message.clone(),
            });
            record.view.updated_at = Utc::now().to_rfc3339();
        }
        drop(state);
        tracing::error!(job_id = %id, error = %message, "Job 失败");
    }

    pub(crate) async fn set_progress(&self, id: &str, progress: JobProgress) {
        let mut state = self.inner.state.lock().await;
        if let Some(record) = state.jobs.get_mut(id)
            && !record.view.state.is_terminal()
        {
            record.view.progress = Some(progress);
            record.view.updated_at = Utc::now().to_rfc3339();
        }
        drop(state);
        self.publish_view(id).await;
    }

    pub(crate) async fn is_cancelled(&self, id: &str) -> bool {
        self.inner
            .state
            .lock()
            .await
            .jobs
            .get(id)
            .is_some_and(|record| record.view.state == JobState::Cancelled)
    }

    pub(crate) async fn publish_view(&self, id: &str) {
        let (event, removed) = {
            let mut state = self.inner.state.lock().await;
            let Some(record) = state.jobs.get(id) else {
                return;
            };
            let view = record.view.clone();
            state.event_seq += 1;
            let seq = state.event_seq;
            let event = event_from_view(seq, &view);
            let removed = prune_completed(&mut state, id, self.inner.config.completed_job_limit);
            (event, removed)
        };
        {
            let mut history = self.inner.history.lock().await;
            let events = history.entry(id.to_string()).or_default();
            events.push_back(event.clone());
            while events.len() > EVENT_HISTORY_PER_JOB {
                events.pop_front();
            }
            for old in &removed {
                history.remove(old);
            }
        }
        if !removed.is_empty() {
            let mut artifacts = self.inner.artifacts.lock().await;
            for old in removed {
                artifacts.remove(&old);
            }
        }
        let _ = self.inner.events.send(event);
    }

    pub(crate) fn spawn_workers(self: &Arc<Self>) {
        for index in 0..self.inner.config.immediate_workers {
            self.spawn_one(ExecutionClass::Immediate, index);
        }
        for index in 0..self.inner.config.batch_workers {
            self.spawn_one(ExecutionClass::Batch, index);
        }
        for index in 0..self.inner.config.maintenance_workers {
            self.spawn_one(ExecutionClass::Maintenance, index);
        }
    }

    fn spawn_one(self: &Arc<Self>, class: ExecutionClass, index: usize) {
        let platform = Arc::clone(self);
        tokio::spawn(async move {
            worker::run(platform, class, index).await;
        });
    }

    pub(crate) async fn run_agent_effects(
        &self,
        agent: Arc<dyn Agent>,
        job_id: &str,
        owner: &str,
        payload: &Value,
        progress: Option<Arc<dyn ProgressReporter>>,
    ) -> Result<AgentRunOutput, JobClientError> {
        let descriptor = agent.descriptor();
        let transition = descriptor
            .start_transition()
            .ok_or_else(|| JobClientError::Invalid("Agent 缺少 start 转移".to_string()))?;
        let reporter = progress.unwrap_or_else(|| Arc::new(NoopReporter));
        let context = elib_jobs::EffectContext {
            job_id: job_id.to_string(),
            owner: owner.to_string(),
            payload: payload.clone(),
            progress: reporter,
        };
        let mut output = AgentRunOutput {
            artifact: None,
            result: None,
        };
        for effect in transition.effects {
            let effect_output = agent
                .execute_effect(&context, effect, payload)
                .await
                .map_err(agent_error)?;
            output.artifact = effect_output.artifact.or(output.artifact);
            output.result = effect_output.result.or(output.result);
        }
        Ok(output)
    }

    pub(crate) async fn register_artifact(&self, id: &str, artifact: Artifact) {
        self.inner
            .artifacts
            .lock()
            .await
            .insert(id.to_string(), artifact);
    }
}

fn agent_error(error: elib_jobs::AgentError) -> JobClientError {
    match error {
        elib_jobs::AgentError::Business { code, message } => {
            JobClientError::Immediate { code, message }
        }
        other => JobClientError::Invalid(other.to_string()),
    }
}

struct NoopReporter;

impl ProgressReporter for NoopReporter {
    fn report(&self, _progress: JobProgress) {}
}

fn prune_completed(state: &mut SchedulerState, current: &str, limit: usize) -> Vec<String> {
    if !state
        .jobs
        .get(current)
        .is_some_and(|record| record.view.state.is_terminal())
    {
        return Vec::new();
    }
    if !state.completed.iter().any(|id| id == current) {
        state.completed.push_back(current.to_string());
    }
    let mut removed = Vec::new();
    while state.completed.len() > limit {
        let Some(old) = state.completed.pop_front() else {
            break;
        };
        if old != current {
            state.jobs.remove(&old);
            removed.push(old);
        }
    }
    removed
}

pub(crate) fn event_from_view(seq: u64, view: &JobView) -> JobEvent {
    JobEvent {
        seq,
        job_id: view.id.clone(),
        state: view.state,
        progress: view.progress.clone(),
        result: view.result.clone(),
        error: view.error.clone(),
        occurred_at: view.updated_at.clone(),
    }
}
