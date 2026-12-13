use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use elib_app::ReservationError;
use elib_domain::{Reservation, ReservationStatus};
use serde::{Deserialize, Serialize};

use crate::auth::CanManageLoans;
use crate::commands::{acquire_immediate, idempotency_key, immediate_error, request_hash};
use crate::{ApiError, ApiState};

#[derive(Debug, Clone, Serialize)]
pub struct ReservationResponse {
    pub id: String,
    pub book_id: String,
    pub holder_name: String,
    pub reserved_at: String,
    pub released_at: Option<String>,
    pub status: String,
}

impl From<Reservation> for ReservationResponse {
    fn from(reservation: Reservation) -> Self {
        Self {
            id: reservation.id,
            book_id: reservation.book_id,
            holder_name: reservation.holder_name,
            reserved_at: reservation.reserved_at,
            released_at: reservation.released_at,
            status: match reservation.status {
                ReservationStatus::Active => "active".to_string(),
                ReservationStatus::Released => "released".to_string(),
            },
        }
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub struct ReserveRequest {
    pub book_id: String,
    pub holder_name: String,
}

pub async fn reserve(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Json(request): Json<ReserveRequest>,
) -> Result<(StatusCode, Json<ReservationResponse>), ApiError> {
    let _permit = acquire_immediate(&state).await?;
    let key = idempotency_key(&headers)?;
    let hash = request_hash("reserve", &request);
    let value = state
        .jobs
        .execute_immediate(
            "reserve",
            &auth.0.user.id,
            serde_json::json!({
                "owner": auth.0.user.id,
                "book_id": request.book_id,
                "holder_name": request.holder_name,
                "idempotency_key": key,
                "request_hash": hash,
            }),
        )
        .await
        .map_err(immediate_error)?;
    let reservation: elib_domain::Reservation = serde_json::from_value(value).map_err(|error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_DECODE_FAILED",
            "保留结果解析失败",
            error.to_string(),
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(ReservationResponse::from(reservation)),
    ))
}

pub async fn release(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ReservationResponse>, ApiError> {
    let _permit = acquire_immediate(&state).await?;
    let key = idempotency_key(&headers)?;
    let hash = request_hash("release", &id);
    let value = state
        .jobs
        .execute_immediate(
            "release",
            &auth.0.user.id,
            serde_json::json!({
                "owner": auth.0.user.id,
                "reservation_id": id,
                "idempotency_key": key,
                "request_hash": hash,
            }),
        )
        .await
        .map_err(immediate_error)?;
    let reservation: elib_domain::Reservation = serde_json::from_value(value).map_err(|error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_DECODE_FAILED",
            "释放保留结果解析失败",
            error.to_string(),
        )
    })?;
    Ok(Json(ReservationResponse::from(reservation)))
}

#[derive(Debug, Serialize)]
pub struct ReservationListResponse {
    pub items: Vec<ReservationResponse>,
}

pub async fn list_reservations(
    State(state): State<Arc<ApiState>>,
    _auth: CanManageLoans,
) -> Result<Json<ReservationListResponse>, ApiError> {
    let reservations = state
        .reservations
        .list_active()
        .await
        .map_err(ApiError::from)?;
    Ok(Json(ReservationListResponse {
        items: reservations
            .into_iter()
            .map(ReservationResponse::from)
            .collect(),
    }))
}

impl From<ReservationError> for ApiError {
    fn from(error: ReservationError) -> Self {
        match error {
            ReservationError::BookNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "BOOK_NOT_FOUND",
                "图书不存在",
                "找不到要保留的图书",
            ),
            ReservationError::ReservationNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "RESERVATION_NOT_FOUND",
                "保留记录不存在",
                "找不到对应的保留记录",
            ),
            ReservationError::BookWithdrawn => Self::new(
                StatusCode::CONFLICT,
                "BOOK_WITHDRAWN",
                "图书已下架",
                "该书目已下架，不能保留",
            ),
            ReservationError::NotAvailable => Self::new(
                StatusCode::CONFLICT,
                "BOOK_NOT_AVAILABLE",
                "暂无可保留馆藏",
                "该图书当前可借数量为 0",
            ),
            ReservationError::NotActive => Self::new(
                StatusCode::CONFLICT,
                "RESERVATION_NOT_ACTIVE",
                "保留已释放",
                "该保留记录已释放",
            ),
            ReservationError::InvalidHolder => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_HOLDER",
                "保留人不合法",
                "保留人姓名不能为空，且不超过 64 个字符",
            ),
            ReservationError::Repository(message) => {
                tracing::error!(%message, "保留数据库错误");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "RESERVATION_ERROR",
                    "保留操作失败",
                    "数据库操作失败，请查看服务端日志",
                )
            }
        }
    }
}
