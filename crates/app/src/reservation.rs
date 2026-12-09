use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_domain::{BookStatus, Reservation, ReservationStatus};
use thiserror::Error;
use uuid::Uuid;

use crate::Clock;
use crate::catalog::{BookRepository, RepositoryError};

#[async_trait]
pub trait ReservationRepository: Send + Sync {
    async fn create(&self, reservation: &Reservation) -> Result<(), ReservationRepositoryError>;
    async fn find_by_id(&self, id: &str)
    -> Result<Option<Reservation>, ReservationRepositoryError>;
    async fn mark_released(
        &self,
        id: &str,
        released_at: DateTime<Utc>,
        operator_id: &str,
    ) -> Result<bool, ReservationRepositoryError>;
    async fn list_active(&self) -> Result<Vec<Reservation>, ReservationRepositoryError>;
}

#[derive(Debug, Error)]
pub enum ReservationRepositoryError {
    #[error("数据库错误: {0}")]
    Database(String),
    #[error("该图书已无可保留馆藏")]
    NoAvailableCopy,
}

#[derive(Debug, Error)]
pub enum ReservationError {
    #[error("图书不存在")]
    BookNotFound,
    #[error("保留记录不存在")]
    ReservationNotFound,
    #[error("该图书已下架")]
    BookWithdrawn,
    #[error("该图书已无可保留馆藏")]
    NotAvailable,
    #[error("该保留记录已释放")]
    NotActive,
    #[error("保留人姓名不能为空，且不超过 64 个字符")]
    InvalidHolder,
    #[error("数据库错误: {0}")]
    Repository(String),
}

impl From<ReservationRepositoryError> for ReservationError {
    fn from(error: ReservationRepositoryError) -> Self {
        match error {
            ReservationRepositoryError::Database(message) => Self::Repository(message),
            ReservationRepositoryError::NoAvailableCopy => Self::NotAvailable,
        }
    }
}

impl From<RepositoryError> for ReservationError {
    fn from(error: RepositoryError) -> Self {
        match error {
            RepositoryError::Database(message) => Self::Repository(message),
            RepositoryError::Conflict => Self::Repository("书目冲突".to_string()),
            RepositoryError::NotFound => Self::BookNotFound,
        }
    }
}

pub struct ReservationService {
    reservations: Arc<dyn ReservationRepository>,
    books: Arc<dyn BookRepository>,
    clock: Arc<dyn Clock>,
}

impl ReservationService {
    pub fn new(
        reservations: Arc<dyn ReservationRepository>,
        books: Arc<dyn BookRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            reservations,
            books,
            clock,
        }
    }

    pub async fn reserve(
        &self,
        operator_id: &str,
        book_id: &str,
        holder_name: &str,
    ) -> Result<Reservation, ReservationError> {
        let holder_name = holder_name.trim();
        if holder_name.is_empty() || holder_name.chars().count() > 64 {
            return Err(ReservationError::InvalidHolder);
        }

        let Some(book) = self.books.find_by_id(book_id).await? else {
            return Err(ReservationError::BookNotFound);
        };
        if !matches!(book.status, BookStatus::Active) {
            return Err(ReservationError::BookWithdrawn);
        }
        if book.available_copies <= 0 {
            return Err(ReservationError::NotAvailable);
        }

        let now = self.clock.now();
        let reservation = Reservation {
            id: Uuid::now_v7().to_string(),
            book_id: book_id.to_string(),
            holder_name: holder_name.to_string(),
            reserved_at: now.to_rfc3339(),
            released_at: None,
            status: ReservationStatus::Active,
            operator_id: operator_id.to_string(),
            release_operator_id: None,
            created_at: now.to_rfc3339(),
        };
        self.reservations.create(&reservation).await?;
        Ok(reservation)
    }

    pub async fn release(
        &self,
        operator_id: &str,
        reservation_id: &str,
    ) -> Result<Reservation, ReservationError> {
        let Some(mut reservation) = self.reservations.find_by_id(reservation_id).await? else {
            return Err(ReservationError::ReservationNotFound);
        };
        if reservation.status != ReservationStatus::Active {
            return Err(ReservationError::NotActive);
        }

        let now = self.clock.now();
        if !self
            .reservations
            .mark_released(reservation_id, now, operator_id)
            .await?
        {
            return Err(ReservationError::NotActive);
        }

        reservation.status = ReservationStatus::Released;
        reservation.released_at = Some(now.to_rfc3339());
        reservation.release_operator_id = Some(operator_id.to_string());
        Ok(reservation)
    }

    pub async fn list_active(&self) -> Result<Vec<Reservation>, ReservationError> {
        self.reservations.list_active().await.map_err(Into::into)
    }
}
