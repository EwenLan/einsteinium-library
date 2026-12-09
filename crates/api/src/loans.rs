use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use elib_app::LoanError;
use elib_domain::{Loan, LoanStatus};
use serde::{Deserialize, Serialize};

use crate::auth::CanManageLoans;
use crate::{ApiError, ApiState};

#[derive(Debug, Clone, Serialize)]
pub struct LoanResponse {
    pub id: String,
    pub book_id: String,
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

#[derive(Debug, Deserialize)]
pub struct BorrowRequest {
    pub book_id: String,
    pub borrower_name: String,
}

pub async fn borrow(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    Json(request): Json<BorrowRequest>,
) -> Result<(StatusCode, Json<LoanResponse>), ApiError> {
    let loan = state
        .loans
        .borrow(&auth.0.user.id, &request.book_id, &request.borrower_name)
        .await
        .map_err(ApiError::from)?;
    Ok((StatusCode::CREATED, Json(LoanResponse::from(loan))))
}

pub async fn return_loan(
    State(state): State<Arc<ApiState>>,
    auth: CanManageLoans,
    Path(id): Path<String>,
) -> Result<Json<LoanResponse>, ApiError> {
    let loan = state
        .loans
        .return_loan(&auth.0.user.id, &id)
        .await
        .map_err(ApiError::from)?;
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
