use async_trait::async_trait;
use elib_domain::{Loan, Reservation};
use thiserror::Error;

/// 一次短命令的结果；replayed=true 表示命中了首次响应缓存。
#[derive(Debug, Clone)]
pub struct CommandOutcome<T> {
    pub value: T,
    pub replayed: bool,
}

/// Immediate 短事务端口。实现方负责把业务写和幂等记录放进同一个事务。
#[async_trait]
pub trait ImmediateCommands: Send + Sync {
    async fn borrow(
        &self,
        operator_id: &str,
        book_id: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError>;

    async fn borrow_uncoded(
        &self,
        operator_id: &str,
        isbn13: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError>;

    async fn return_uncoded(
        &self,
        operator_id: &str,
        isbn13: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError>;

    async fn return_loan(
        &self,
        operator_id: &str,
        loan_id: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError>;

    async fn reserve(
        &self,
        operator_id: &str,
        book_id: &str,
        holder_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Reservation>, CommandError>;

    async fn release(
        &self,
        operator_id: &str,
        reservation_id: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Reservation>, CommandError>;
}

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("图书不存在")]
    BookNotFound,
    #[error("借阅记录不存在")]
    LoanNotFound,
    #[error("保留记录不存在")]
    ReservationNotFound,
    #[error("该图书已无可借/可保留馆藏")]
    NotAvailable,
    #[error("该图书已下架")]
    BookWithdrawn,
    #[error("该记录已结束或不存在")]
    NotActive,
    #[error("借阅人姓名不能为空，且不超过 64 个字符")]
    InvalidBorrower,
    #[error("同一读者已借阅该题名的无编码馆藏")]
    UncodedAlreadyBorrowed,
    #[error("该题名没有可借的无编码馆藏")]
    NoUncodedCopy,
    #[error("该读者没有该书目的在借无编码馆藏")]
    UncodedLoanNotFound,
    #[error("保留人姓名不能为空，且不超过 64 个字符")]
    InvalidHolder,
    #[error("同一 Idempotency-Key 的请求体不一致")]
    IdempotencyConflict,
    #[error("同一 Idempotency-Key 的请求正在处理中，请稍后重试")]
    IdempotencyInProgress,
    #[error("数据库错误: {0}")]
    Database(String),
}
