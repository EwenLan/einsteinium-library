use std::sync::Arc;

use axum::{Json, extract::State};
use serde::Serialize;

use crate::ApiState;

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
