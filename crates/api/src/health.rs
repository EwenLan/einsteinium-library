use std::sync::Arc;

use axum::{Json, extract::State};
use serde::Serialize;

use crate::FlowStats;
use crate::auth::CanQuery;
use crate::{ApiError, ApiState};

#[derive(Serialize)]
pub(crate) struct HealthResponse {
    status: &'static str,
    version: &'static str,
    providers: Vec<&'static str>,
    https_enabled: bool,
    proxy_configured: bool,
    lan_url: String,
}

pub(crate) async fn health(State(state): State<Arc<ApiState>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: state.version,
        providers: state.metadata.provider_names(),
        https_enabled: state.https_enabled,
        proxy_configured: state.proxy_configured,
        lan_url: state.lan_url.clone(),
    })
}

#[derive(Serialize)]
pub(crate) struct MetricsResponse {
    #[serde(flatten)]
    jobs: elib_jobs::JobStats,
    flow: FlowStats,
}

#[derive(Serialize)]
pub(crate) struct ReadyResponse {
    status: &'static str,
    jobs: elib_jobs::JobStats,
}

pub(crate) async fn ready(
    State(state): State<Arc<ApiState>>,
) -> Result<Json<ReadyResponse>, ApiError> {
    state.readiness.check().await.map_err(|message| {
        ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "NOT_READY",
            "服务未就绪",
            message,
        )
    })?;
    Ok(Json(ReadyResponse {
        status: "ready",
        jobs: state.jobs.stats().await.map_err(|error| {
            ApiError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "JOB_SERVICE_UNAVAILABLE",
                "任务服务未就绪",
                error.to_string(),
            )
        })?,
    }))
}

pub(crate) async fn metrics(
    State(state): State<Arc<ApiState>>,
    _auth: CanQuery,
) -> Result<Json<MetricsResponse>, ApiError> {
    let jobs = state.jobs.stats().await.map_err(|error| {
        ApiError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "METRICS_FAILED",
            "指标读取失败",
            error.to_string(),
        )
    })?;
    Ok(Json(MetricsResponse {
        jobs,
        flow: state.flow.stats(),
    }))
}
