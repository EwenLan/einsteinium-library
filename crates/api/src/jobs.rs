use std::convert::Infallible;
use std::sync::Arc;

use async_stream::stream;
use axum::{
    Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use elib_app::AuthContext;
use elib_jobs::{JobClientError, JobEvent, JobSubmission, JobView};
use serde::Serialize;
use serde_json::json;

use crate::auth::{CanExport, CanQuery};
use crate::{ApiError, ApiState};

const EXPORT_KIND: &str = "export_catalog";

#[derive(Debug, Serialize)]
pub struct JobSubmitted {
    pub job_id: String,
    pub events_url: String,
    pub download_url: String,
}

pub async fn submit_export(
    State(state): State<Arc<ApiState>>,
    auth: CanExport,
) -> Result<(StatusCode, Json<JobSubmitted>), ApiError> {
    let job = state
        .jobs
        .submit(JobSubmission {
            kind: EXPORT_KIND.to_string(),
            owner: auth.0.user.id.clone(),
            payload: json!({}),
        })
        .await
        .map_err(job_error)?;
    tracing::info!(job_id = %job.id, actor = %auth.0.user.username, "提交导出 Job");
    Ok((
        StatusCode::ACCEPTED,
        Json(JobSubmitted {
            job_id: job.id.clone(),
            events_url: format!("/api/v1/jobs/{}/events", job.id),
            download_url: format!("/api/v1/jobs/{}/download", job.id),
        }),
    ))
}

pub async fn get_job(
    State(state): State<Arc<ApiState>>,
    auth: CanQuery,
    Path(id): Path<String>,
) -> Result<Json<JobView>, ApiError> {
    let job = load_owned_job(&state, &auth.0, &id).await?;
    Ok(Json(job))
}

pub async fn events(
    State(state): State<Arc<ApiState>>,
    auth: CanQuery,
    headers: axum::http::HeaderMap,
    connect: ConnectInfo<std::net::SocketAddr>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let _job = load_owned_job(&state, &auth.0, &id).await?;
    let ip = crate::flow::client_ip(&headers, Some(&connect));
    let permit = state
        .sse_limiter
        .try_acquire(&auth.0.user.id, &ip)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "SSE_BUSY",
                "实时连接已满",
                "当前 SSE 连接数已达上限，请稍后重试",
            )
        })?;
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let subscription = state
        .jobs
        .subscribe(&id, last_event_id)
        .await
        .map_err(job_error)?;
    let stream = stream! {
        let _permit = permit;
        if subscription.replay.is_empty() {
            yield Ok::<Event, Infallible>(snapshot_event(&subscription.snapshot));
        } else {
            for event in &subscription.replay {
                yield Ok::<Event, Infallible>(job_event(event));
            }
        }
        if subscription.snapshot.state.is_terminal() {
            return;
        }
        let mut receiver = subscription.receiver;
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    if !event_belongs_to_job(&event, &id) {
                        continue;
                    }
                    let terminal = event.state.is_terminal();
                    yield Ok(job_event(&event));
                    if terminal {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    yield Ok(Event::default().event("resync").data("{}"));
                    break;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(response)
}

pub async fn download(
    State(state): State<Arc<ApiState>>,
    auth: CanExport,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let _job = load_owned_job(&state, &auth.0, &id).await?;
    let Some(artifact) = state.jobs.artifact(&id).await.map_err(job_error)? else {
        tracing::warn!(job_id = %id, "下载时产物不存在");
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "JOB_ARTIFACT_NOT_FOUND",
            "导出文件尚未生成",
            "任务尚未完成或文件已随重启丢失",
        ));
    };
    let mut response = Response::new(axum::body::Body::from(artifact.bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&artifact.content_type).map_err(|_| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "JOB_ARTIFACT_INVALID",
                "导出文件类型非法",
                "服务端生成的文件元数据异常",
            )
        })?,
    );
    let disposition = format!("attachment; filename=\"{}\"", artifact.filename);
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(|_| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "JOB_ARTIFACT_INVALID",
                "导出文件名称非法",
                "服务端生成的文件元数据异常",
            )
        })?,
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

async fn load_owned_job(
    state: &ApiState,
    auth: &AuthContext,
    id: &str,
) -> Result<JobView, ApiError> {
    let job = state
        .jobs
        .get(id)
        .await
        .map_err(job_error)?
        .ok_or_else(job_not_found)?;
    if job.owner != auth.user.id && !auth.user.can_manage_users() {
        return Err(job_not_found());
    }
    Ok(job)
}

fn snapshot_event(job: &JobView) -> Event {
    let data = serde_json::to_string(job).unwrap_or_else(|_| "{}".to_string());
    Event::default().event("snapshot").data(data)
}

fn job_event(event: &JobEvent) -> Event {
    let data = serde_json::to_string(event).unwrap_or_else(|_| "{}".to_string());
    Event::default()
        .id(event.seq.to_string())
        .event("job")
        .data(data)
}

fn job_error(error: JobClientError) -> ApiError {
    match error {
        JobClientError::NotFound => job_not_found(),
        JobClientError::QueueFull => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "JOB_QUEUE_FULL",
            "任务队列已满",
            "请稍后重试",
        ),
        JobClientError::UnsupportedKind(message) => ApiError::new(
            StatusCode::BAD_REQUEST,
            "JOB_KIND_UNSUPPORTED",
            "不支持的任务类型",
            message,
        ),
        JobClientError::Invalid(message) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "JOB_INVALID",
            "任务参数非法",
            message,
        ),
        JobClientError::Unavailable => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "JOB_UNAVAILABLE",
            "任务服务不可用",
            "请稍后重试",
        ),
        JobClientError::Immediate { code, message } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "JOB_IMMEDIATE_FAILED",
            "即时操作失败",
            format!("{code}: {message}"),
        ),
    }
}

fn event_belongs_to_job(event: &JobEvent, job_id: &str) -> bool {
    event.job_id == job_id
}

fn job_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "JOB_NOT_FOUND",
        "任务不存在",
        "任务可能已完成清理，或服务重启后任务已丢失",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_events_from_other_jobs() {
        let event = JobEvent {
            seq: 1,
            job_id: "job-a".to_string(),
            state: elib_jobs::JobState::Succeeded,
            progress: None,
            result: None,
            error: None,
            occurred_at: String::new(),
        };
        assert!(event_belongs_to_job(&event, "job-a"));
        assert!(!event_belongs_to_job(&event, "job-b"));
    }
}
