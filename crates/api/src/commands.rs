use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use elib_app::{CommandError, CommandOutcome};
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

pub(crate) fn command_outcome<T>(outcome: CommandOutcome<T>) -> T {
    let _ = outcome.replayed;
    outcome.value
}

pub(crate) fn command_error(error: CommandError) -> ApiError {
    match error {
        CommandError::BookNotFound => ApiError::new(
            StatusCode::NOT_FOUND,
            "BOOK_NOT_FOUND",
            "图书不存在",
            "找不到对应图书",
        ),
        CommandError::LoanNotFound => ApiError::new(
            StatusCode::NOT_FOUND,
            "LOAN_NOT_FOUND",
            "借阅记录不存在",
            "找不到对应借阅记录",
        ),
        CommandError::ReservationNotFound => ApiError::new(
            StatusCode::NOT_FOUND,
            "RESERVATION_NOT_FOUND",
            "保留记录不存在",
            "找不到对应保留记录",
        ),
        CommandError::NotAvailable => ApiError::new(
            StatusCode::CONFLICT,
            "BOOK_NOT_AVAILABLE",
            "暂无可操作馆藏",
            "该图书当前没有可借/可保留馆藏",
        ),
        CommandError::BookWithdrawn => ApiError::new(
            StatusCode::CONFLICT,
            "BOOK_WITHDRAWN",
            "图书已下架",
            "该书目已下架，不能借出或保留",
        ),
        CommandError::NotActive => ApiError::new(
            StatusCode::CONFLICT,
            "COMMAND_NOT_ACTIVE",
            "记录已结束",
            "该借阅/保留记录已经结束",
        ),
        CommandError::InvalidBorrower | CommandError::InvalidHolder => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_NAME",
            "姓名不合法",
            "姓名不能为空，且不超过 64 个字符",
        ),
        CommandError::IdempotencyConflict => ApiError::new(
            StatusCode::CONFLICT,
            "IDEMPOTENCY_CONFLICT",
            "幂等键冲突",
            "同一 Idempotency-Key 的请求体不一致",
        ),
        CommandError::IdempotencyInProgress => ApiError::new(
            StatusCode::CONFLICT,
            "IDEMPOTENCY_IN_PROGRESS",
            "请求正在处理中",
            "请稍后使用同一 Idempotency-Key 重试",
        ),
        CommandError::Database(message) => {
            tracing::error!(%message, "Immediate 命令数据库错误");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "COMMAND_FAILED",
                "操作失败",
                "数据库事务失败，请查看服务端日志",
            )
        }
    }
}
