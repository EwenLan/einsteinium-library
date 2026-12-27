use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use elib_app::LoanError;
use elib_domain::{Loan, LoanStatus, normalize_isbn};
use serde::{Deserialize, Serialize};

use crate::auth::CanManageLoans;
use crate::commands::{acquire_immediate, idempotency_key, immediate_error, request_hash};
use crate::{ApiError, ApiState};

#[derive(Debug, Clone, Serialize)]
pub struct LoanResponse {
    pub id: String,
    pub book_id: String,
    pub item_id: Option<String>,
    pub borrower_name: String,
    pub borrowed_at: String,
    pub due_at: String,
    pub returned_at: Option<String>,
    pub status: String,
}

impl From<Loan> for LoanResponse {
    fn from(loan: Loan) -> Self {
        Self {
            id: loan.id,
            book_id: loan.book_id,
            item_id: loan.item_id,
            borrower_name: loan.borrower_name,
            borrowed_at: loan.borrowed_at,
            due_at: loan.due_at,
            returned_at: loan.returned_at,
            status: match loan.status {
                LoanStatus::Active => "active".to_string(),
                LoanStatus::Returned => "returned".to_string(),
            },
        }
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub struct BorrowRequest {
    pub book_id: String,
    pub borrower_name: String,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub struct UncodedLoanRequest {
    pub isbn: String,
    pub borrower_name: String,
}

pub async fn borrow(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Json(request): Json<BorrowRequest>,
) -> Result<(StatusCode, Json<LoanResponse>), ApiError> {
    let _permit = acquire_immediate(&state).await?;
    let key = idempotency_key(&headers)?;
    let hash = request_hash("borrow", &request);
    let value = state
        .jobs
        .execute_immediate(
            "borrow",
            &auth.0.user.id,
            serde_json::json!({
                "owner": auth.0.user.id,
                "book_id": request.book_id,
                "borrower_name": request.borrower_name,
                "idempotency_key": key,
                "request_hash": hash,
            }),
        )
        .await
        .map_err(immediate_error)?;
    let loan: elib_domain::Loan = serde_json::from_value(value).map_err(|error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_DECODE_FAILED",
            "借出结果解析失败",
            error.to_string(),
        )
    })?;
    Ok((StatusCode::CREATED, Json(LoanResponse::from(loan))))
}

pub async fn borrow_uncoded(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Json(request): Json<UncodedLoanRequest>,
) -> Result<(StatusCode, Json<LoanResponse>), ApiError> {
    uncoded_command(
        state,
        auth,
        headers,
        request,
        "borrow_uncoded",
        StatusCode::CREATED,
    )
    .await
}

pub async fn return_uncoded(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Json(request): Json<UncodedLoanRequest>,
) -> Result<(StatusCode, Json<LoanResponse>), ApiError> {
    uncoded_command(
        state,
        auth,
        headers,
        request,
        "return_uncoded",
        StatusCode::OK,
    )
    .await
}

async fn uncoded_command(
    state: Arc<ApiState>,
    auth: CanManageLoans,
    headers: HeaderMap,
    request: UncodedLoanRequest,
    kind: &str,
    status: StatusCode,
) -> Result<(StatusCode, Json<LoanResponse>), ApiError> {
    let _permit = acquire_immediate(&state).await?;
    let key = idempotency_key(&headers)?;
    let isbn13 = normalize_isbn(&request.isbn).map_err(|_| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_ISBN",
            "ISBN 不合法",
            "请输入合法的 ISBN-10 或 ISBN-13",
        )
    })?;
    let hash = request_hash(
        kind,
        &serde_json::json!({"isbn": isbn13, "borrower_name": request.borrower_name}),
    );
    let value = state
        .jobs
        .execute_immediate(
            kind,
            &auth.0.user.id,
            serde_json::json!({
                "owner": auth.0.user.id,
                "isbn13": isbn13,
                "borrower_name": request.borrower_name,
                "idempotency_key": key,
                "request_hash": hash,
            }),
        )
        .await
        .map_err(immediate_error)?;
    let loan: elib_domain::Loan = serde_json::from_value(value).map_err(|error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_DECODE_FAILED",
            "借还结果解析失败",
            error.to_string(),
        )
    })?;
    Ok((status, Json(LoanResponse::from(loan))))
}

pub async fn return_loan(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<LoanResponse>, ApiError> {
    let _permit = acquire_immediate(&state).await?;
    let key = idempotency_key(&headers)?;
    let hash = request_hash("return", &id);
    let value = state
        .jobs
        .execute_immediate(
            "return_loan",
            &auth.0.user.id,
            serde_json::json!({
                "owner": auth.0.user.id,
                "loan_id": id,
                "idempotency_key": key,
                "request_hash": hash,
            }),
        )
        .await
        .map_err(immediate_error)?;
    let loan: elib_domain::Loan = serde_json::from_value(value).map_err(|error| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMAND_DECODE_FAILED",
            "归还结果解析失败",
            error.to_string(),
        )
    })?;
    Ok(Json(LoanResponse::from(loan)))
}

#[derive(Debug, Serialize)]
pub struct LoanListResponse {
    pub items: Vec<LoanResponse>,
}

pub async fn list_loans(
    State(state): State<Arc<ApiState>>,
    _auth: CanManageLoans,
) -> Result<Json<LoanListResponse>, ApiError> {
    let loans = state.loans.list_active().await.map_err(ApiError::from)?;
    Ok(Json(LoanListResponse {
        items: loans.into_iter().map(LoanResponse::from).collect(),
    }))
}

impl From<LoanError> for ApiError {
    fn from(error: LoanError) -> Self {
        match error {
            LoanError::BookNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "BOOK_NOT_FOUND",
                "图书不存在",
                "找不到要借出的图书",
            ),
            LoanError::LoanNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "LOAN_NOT_FOUND",
                "借阅记录不存在",
                "找不到对应的借阅记录",
            ),
            LoanError::NotAvailable => Self::new(
                StatusCode::CONFLICT,
                "BOOK_NOT_AVAILABLE",
                "暂无可借馆藏",
                "该图书当前可借数量为 0",
            ),
            LoanError::BookWithdrawn => Self::new(
                StatusCode::CONFLICT,
                "BOOK_WITHDRAWN",
                "图书已下架",
                "该书目已下架，不能借出",
            ),
            LoanError::NotActive => Self::new(
                StatusCode::CONFLICT,
                "LOAN_NOT_ACTIVE",
                "借阅已结束",
                "该借阅记录已归还或不可用",
            ),
            LoanError::InvalidBorrower => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_BORROWER",
                "借阅人不合法",
                "借阅人姓名不能为空，且不超过 64 个字符",
            ),
            LoanError::Repository(message) => {
                tracing::error!(%message, "借阅数据库错误");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "LOAN_ERROR",
                    "借阅操作失败",
                    "数据库操作失败，请查看服务端日志",
                )
            }
        }
    }
}
