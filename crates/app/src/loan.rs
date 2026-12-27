use std::sync::Arc;

use async_trait::async_trait;
use elib_domain::Loan;
use thiserror::Error;

#[async_trait]
pub trait LoanRepository: Send + Sync {
    async fn list_active(&self) -> Result<Vec<Loan>, LoanRepositoryError>;
}

#[derive(Debug, Error)]
pub enum LoanRepositoryError {
    #[error("数据库错误: {0}")]
    Database(String),
    #[error("该图书已无可借馆藏")]
    NoAvailableCopy,
}

#[derive(Debug, Error)]
pub enum LoanError {
    #[error("图书不存在")]
    BookNotFound,
    #[error("借阅记录不存在")]
    LoanNotFound,
    #[error("该图书已无可借馆藏")]
    NotAvailable,
    #[error("该图书已下架")]
    BookWithdrawn,
    #[error("该借阅记录已归还或不存在")]
    NotActive,
    #[error("借阅人姓名不能为空，且不超过 64 个字符")]
    InvalidBorrower,
    #[error("数据库错误: {0}")]
    Repository(String),
}

impl From<LoanRepositoryError> for LoanError {
    fn from(error: LoanRepositoryError) -> Self {
        match error {
            LoanRepositoryError::Database(message) => Self::Repository(message),
            LoanRepositoryError::NoAvailableCopy => Self::NotAvailable,
        }
    }
}

pub struct LoanService {
    loans: Arc<dyn LoanRepository>,
}

impl LoanService {
    pub fn new(loans: Arc<dyn LoanRepository>) -> Self {
        Self { loans }
    }

    pub async fn list_active(&self) -> Result<Vec<Loan>, LoanError> {
        self.loans.list_active().await.map_err(Into::into)
    }
}
