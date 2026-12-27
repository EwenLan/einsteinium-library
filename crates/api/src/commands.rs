use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use elib_jobs::JobClientError;
use sha2::{Digest, Sha256};
use tokio::sync::OwnedSemaphorePermit;

use crate::{ApiError, ApiState};

const IDEMPOTENCY_HEADER: &str = "idempotency-key";
const MAX_IDEMPOTENCY_KEY_LEN: usize = 128;

pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<String, ApiError> {
    let value = headers
        .get(IDEMPOTENCY_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "IDEMPOTENCY_KEY_REQUIRED",
                "缺少幂等键",
                "写操作必须提供 Idempotency-Key 请求头",
            )
        })?;
    if value.chars().count() > MAX_IDEMPOTENCY_KEY_LEN {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "IDEMPOTENCY_KEY_INVALID",
            "幂等键过长",
            "Idempotency-Key 不能超过 128 个字符",
        ));
    }
    Ok(value.to_string())
}

pub(crate) fn request_hash<T: serde::Serialize>(endpoint: &str, payload: &T) -> String {
    let body = serde_json::to_string(payload).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(endpoint.as_bytes());
    hasher.update([0]);
    hasher.update(body.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub(crate) async fn acquire_immediate(
    state: &Arc<ApiState>,
) -> Result<OwnedSemaphorePermit, ApiError> {
    state.immediate_gate.acquire().await.map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "COMMAND_BUSY",
            "系统繁忙",
            "当前借还/保留请求过多，请稍后重试",
        )
    })
}

pub(crate) fn immediate_error(error: JobClientError) -> ApiError {
    match error {
        JobClientError::Immediate { code, message } => immediate_code_error(&code, &message),
        other => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_FAILED",
            "操作失败",
            other.to_string(),
        ),
    }
}

fn immediate_code_error(code: &str, message: &str) -> ApiError {
    let (status, title) = match code {
        "BOOK_NOT_FOUND" | "LOAN_NOT_FOUND" | "RESERVATION_NOT_FOUND" => {
            (StatusCode::NOT_FOUND, "记录不存在")
        }
        "BOOK_NOT_AVAILABLE" | "NO_UNCODED_COPY" | "UNCODED_ALREADY_BORROWED" => {
            (StatusCode::CONFLICT, "暂无可操作馆藏")
        }
        "UNCODED_LOAN_NOT_FOUND" => (StatusCode::NOT_FOUND, "没有可归还的无编码借阅"),
        "BOOK_WITHDRAWN" => (StatusCode::CONFLICT, "图书已下架"),
        "COMMAND_NOT_ACTIVE" => (StatusCode::CONFLICT, "记录已结束"),
        "IDEMPOTENCY_CONFLICT" => (StatusCode::CONFLICT, "幂等键冲突"),
        "IDEMPOTENCY_IN_PROGRESS" => (StatusCode::CONFLICT, "请求正在处理中"),
        "INVALID_NAME" | "COMMAND_INVALID" => {
            (StatusCode::UNPROCESSABLE_ENTITY, "姓名或参数不合法")
        }
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "操作失败"),
    };
    ApiError::new(status, "COMMAND_FAILED", title, message)
}
