use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use elib_domain::{Loan, LoanStatus};
use thiserror::Error;
use uuid::Uuid;

use crate::Clock;
use crate::catalog::{BookRepository, RepositoryError};

const LOAN_DAYS: i64 = 30;

#[async_trait]
pub trait LoanRepository: Send + Sync {
    async fn create(&self, loan: &Loan) -> Result<(), LoanRepositoryError>;
    async fn find_by_id(&self, id: &str) -> Result<Option<Loan>, LoanRepositoryError>;
    async fn mark_returned(
        &self,
        id: &str,
        returned_at: DateTime<Utc>,
        operator_id: &str,
    ) -> Result<bool, LoanRepositoryError>;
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

impl From<RepositoryError> for LoanError {
    fn from(error: RepositoryError) -> Self {
        match error {
            RepositoryError::Database(message) => Self::Repository(message),
            RepositoryError::Conflict => Self::Repository("书目冲突".to_string()),
            RepositoryError::NotFound => Self::BookNotFound,
        }
    }
}

pub struct LoanService {
    loans: Arc<dyn LoanRepository>,
    books: Arc<dyn BookRepository>,
    clock: Arc<dyn Clock>,
}

impl LoanService {
    pub fn new(
        loans: Arc<dyn LoanRepository>,
        books: Arc<dyn BookRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            loans,
            books,
            clock,
        }
    }

    pub async fn borrow(
        &self,
        operator_id: &str,
        book_id: &str,
        borrower_name: &str,
    ) -> Result<Loan, LoanError> {
        let borrower_name = borrower_name.trim();
        if borrower_name.is_empty() || borrower_name.chars().count() > 64 {
            return Err(LoanError::InvalidBorrower);
        }

        let Some(book) = self.books.find_by_id(book_id).await? else {
            return Err(LoanError::BookNotFound);
        };
        if !matches!(book.status, elib_domain::BookStatus::Active) {
            return Err(LoanError::BookWithdrawn);
        }
        if book.available_copies <= 0 {
            return Err(LoanError::NotAvailable);
        }

        let now = self.clock.now();
        let loan = Loan {
            id: Uuid::now_v7().to_string(),
            book_id: book_id.to_string(),
            borrower_name: borrower_name.to_string(),
            borrowed_at: now.to_rfc3339(),
            due_at: (now + Duration::days(LOAN_DAYS)).to_rfc3339(),
            returned_at: None,
            status: LoanStatus::Active,
            operator_id: operator_id.to_string(),
            return_operator_id: None,
            created_at: now.to_rfc3339(),
        };

        self.loans.create(&loan).await?;
        Ok(loan)
    }

    pub async fn return_loan(&self, operator_id: &str, loan_id: &str) -> Result<Loan, LoanError> {
        let Some(mut loan) = self.loans.find_by_id(loan_id).await? else {
            return Err(LoanError::LoanNotFound);
        };
        if loan.status != LoanStatus::Active {
            return Err(LoanError::NotActive);
        }

        let now = self.clock.now();
        if !self.loans.mark_returned(loan_id, now, operator_id).await? {
            return Err(LoanError::NotActive);
        }

        loan.returned_at = Some(now.to_rfc3339());
        loan.return_operator_id = Some(operator_id.to_string());
        loan.status = LoanStatus::Returned;
        Ok(loan)
    }

    pub async fn list_active(&self) -> Result<Vec<Loan>, LoanError> {
        self.loans.list_active().await.map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loan_duration_is_thirty_days() {
        assert_eq!(LOAN_DAYS, 30);
    }
}
