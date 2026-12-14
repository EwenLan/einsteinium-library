use std::sync::Arc;
use std::time::Duration;

use elib_jobs::{ExecutionClass, JobProgress, JobState, ProgressReporter};
use tokio::time::sleep;

use crate::platform::AgentPlatform;

const WORKER_IDLE_POLL: Duration = Duration::from_millis(100);

pub(crate) async fn run(platform: Arc<AgentPlatform>, class: ExecutionClass, index: usize) {
    let worker_id = format!("{class}-{index}");
    loop {
        let Some(job_id) = take_next(&platform, &class).await else {
            break;
        };
        if platform.is_cancelled(&job_id).await {
            continue;
        }
        tracing::debug!(worker = %worker_id, job_id = %job_id, "领取 Job");
        run_job(&platform, &job_id).await;
    }
}

async fn take_next(platform: &Arc<AgentPlatform>, class: &ExecutionClass) -> Option<String> {
    loop {
        {
            let mut state = platform.inner.state.lock().await;
            if let Some(queue) = state.queues.get_mut(class)
                && let Some(queued) = queue.pop()
            {
                state.queued_total = state.queued_total.saturating_sub(1);
                return Some(queued.job_id);
            }
        }
        if *platform.inner.shutdown.borrow() {
            return None;
        }
        let notified = platform.inner.notify.notified();
        tokio::select! {
            _ = notified => {}
            _ = sleep(WORKER_IDLE_POLL) => {}
        }
    }
}

async fn run_job(platform: &Arc<AgentPlatform>, job_id: &str) {
    let Some((agent, owner, payload)) = prepare_job(platform, job_id).await else {
        return;
    };
    platform.mark_running(job_id).await;
    platform.publish_view(job_id).await;
    if platform.is_cancelled(job_id).await {
        return;
    }
    let reporter: std::sync::Arc<dyn ProgressReporter> = std::sync::Arc::new(JobProgressReporter {
        platform: std::sync::Arc::clone(platform),
        job_id: job_id.to_string(),
    });
    let output = platform
        .run_agent_effects(agent, job_id, &owner, &payload, Some(reporter))
        .await;
    if platform.is_cancelled(job_id).await {
        return;
    }
    match output {
        Ok(output) => {
            tracing::info!(job_id, "worker: before register");
            if let Some(artifact) = output.artifact {
                platform.register_artifact(job_id, artifact).await;
            }
            tracing::info!(job_id, "worker: after register");
            platform.mark_succeeded(job_id, output.result).await;
            tracing::info!(job_id, "worker: after mark_succeeded");
            platform.publish_view(job_id).await;
            tracing::info!(job_id, "worker: after publish");
        }
        Err(error) => {
            platform.mark_failed(job_id, error.to_string()).await;
            platform.publish_view(job_id).await;
        }
    }
}

async fn prepare_job(
    platform: &Arc<AgentPlatform>,
    job_id: &str,
) -> Option<(
    std::sync::Arc<dyn elib_jobs::Agent>,
    String,
    serde_json::Value,
)> {
    let state = platform.inner.state.lock().await;
    let record = state.jobs.get(job_id)?;
    if record.view.state == JobState::Cancelled {
        return None;
    }
    let agent = platform.inner.registry.get(&record.view.kind)?;
    Some((agent, record.view.owner.clone(), record.payload.clone()))
}

struct JobProgressReporter {
    platform: std::sync::Arc<AgentPlatform>,
    job_id: String,
}

impl ProgressReporter for JobProgressReporter {
    fn report(&self, progress: JobProgress) {
        let platform = std::sync::Arc::clone(&self.platform);
        let job_id = self.job_id.clone();
        tokio::spawn(async move {
            platform.set_progress(&job_id, progress).await;
        });
    }
}
