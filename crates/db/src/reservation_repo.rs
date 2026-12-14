use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_app::{ReservationRepository, ReservationRepositoryError};
use elib_domain::{Reservation, ReservationStatus};
use sqlx::{Row, sqlite::SqliteRow};

use crate::Database;

#[derive(Clone)]
pub struct SqliteReservationRepository {
    db: Database,
}

impl SqliteReservationRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

#[async_trait]
impl ReservationRepository for SqliteReservationRepository {
    async fn create(&self, reservation: &Reservation) -> Result<(), ReservationRepositoryError> {
        let reservation = reservation.clone();
        self.db
            .write_transaction::<(), ReservationRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        INSERT INTO reservations (
                            id, book_id, holder_name, reserved_at, released_at,
                            status, operator_id, release_operator_id, created_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                        "#,
                    )
                    .bind(&reservation.id)
                    .bind(&reservation.book_id)
                    .bind(&reservation.holder_name)
                    .bind(&reservation.reserved_at)
                    .bind(&reservation.released_at)
                    .bind(reservation.status.as_str())
                    .bind(&reservation.operator_id)
                    .bind(&reservation.release_operator_id)
                    .bind(&reservation.created_at)
                    .execute(&mut *tx)
                    .await;

                    match result {
                        Ok(_) => Ok(()),
                        Err(sqlx::Error::Database(error))
                            if error.message().contains("INVALID_HOLDINGS")
                                || error.message().contains("BOOK_NOT_ACTIVE") =>
                        {
                            Err(ReservationRepositoryError::NoAvailableCopy)
                        }
                        Err(error) => Err(ReservationRepositoryError::Database(error.to_string())),
                    }
                })
            })
            .await
    }

    async fn find_by_id(
        &self,
        id: &str,
    ) -> Result<Option<Reservation>, ReservationRepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, book_id, holder_name, reserved_at, released_at, status,
                   operator_id, release_operator_id, created_at
            FROM reservations
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(db_error)?;

        row.as_ref().map(row_to_reservation).transpose()
    }

    async fn mark_released(
        &self,
        id: &str,
        released_at: DateTime<Utc>,
        operator_id: &str,
    ) -> Result<bool, ReservationRepositoryError> {
        let id = id.to_string();
        let operator_id = operator_id.to_string();
        self.db
            .write_transaction::<bool, ReservationRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        UPDATE reservations
                        SET status = 'released', released_at = ?, release_operator_id = ?
                        WHERE id = ? AND status = 'active'
                        "#,
                    )
                    .bind(released_at.to_rfc3339())
                    .bind(&operator_id)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| ReservationRepositoryError::Database(error.to_string()))?;
                    Ok(result.rows_affected() == 1)
                })
            })
            .await
    }

    async fn list_active(&self) -> Result<Vec<Reservation>, ReservationRepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, book_id, holder_name, reserved_at, released_at, status,
                   operator_id, release_operator_id, created_at
            FROM reservations
            WHERE status = 'active'
            ORDER BY reserved_at DESC
            "#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(db_error)?;

        rows.iter().map(row_to_reservation).collect()
    }
}

pub(crate) fn row_to_reservation(
    row: &SqliteRow,
) -> Result<Reservation, ReservationRepositoryError> {
    let status_raw: String = row.try_get("status").map_err(db_error)?;
    let status = status_raw
        .parse::<ReservationStatus>()
        .map_err(|_| ReservationRepositoryError::Database(format!("未知保留状态: {status_raw}")))?;

    Ok(Reservation {
        id: row.try_get("id").map_err(db_error)?,
        book_id: row.try_get("book_id").map_err(db_error)?,
        holder_name: row.try_get("holder_name").map_err(db_error)?,
        reserved_at: row.try_get("reserved_at").map_err(db_error)?,
        released_at: row.try_get("released_at").map_err(db_error)?,
        status,
        operator_id: row.try_get("operator_id").map_err(db_error)?,
        release_operator_id: row.try_get("release_operator_id").map_err(db_error)?,
        created_at: row.try_get("created_at").map_err(db_error)?,
    })
}

fn db_error(error: sqlx::Error) -> ReservationRepositoryError {
    ReservationRepositoryError::Database(error.to_string())
}
