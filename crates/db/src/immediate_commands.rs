use std::sync::Arc;

use async_trait::async_trait;
use chrono::{Duration, Utc};
use elib_app::{Clock, CommandError, CommandOutcome, ImmediateCommands};
use elib_domain::{Loan, LoanStatus, Reservation, ReservationStatus};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::{Database, DbError, WritePriority, loan_repo, reservation_repo};

const LOAN_DAYS: i64 = 30;
const MAX_NAME_CHARS: usize = 64;
const IDEMPOTENCY_TTL_HOURS: i64 = 24;
const RESPONSE_CREATED: u16 = 201;
const RESPONSE_OK: u16 = 200;

pub struct SqliteImmediateCommands {
    db: Database,
    clock: Arc<dyn Clock>,
}

impl SqliteImmediateCommands {
    pub fn new(db: Database, clock: Arc<dyn Clock>) -> Self {
        Self { db, clock }
    }
}

impl From<DbError> for CommandError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

#[async_trait]
impl ImmediateCommands for SqliteImmediateCommands {
    async fn borrow(
        &self,
        operator_id: &str,
        book_id: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let book_id = book_id.to_string();
        let borrower_name = borrower_name.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "borrow", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    validate_name(&borrower_name, true)?;
                    let book = load_book(tx, &book_id).await?;
                    if !book.active {
                        return Err(CommandError::BookWithdrawn);
                    }
                    if book.available <= 0 {
                        return Err(CommandError::NotAvailable);
                    }
                    let loan = Loan {
                        id: Uuid::now_v7().to_string(),
                        book_id: book_id.clone(),
                        borrower_name: borrower_name.trim().to_string(),
                        borrowed_at: now.to_rfc3339(),
                        due_at: (now + Duration::days(LOAN_DAYS)).to_rfc3339(),
                        returned_at: None,
                        status: LoanStatus::Active,
                        operator_id: operator_id.clone(),
                        return_operator_id: None,
                        created_at: now.to_rfc3339(),
                    };
                    insert_loan(tx, &loan).await?;
                    let json = to_json(&loan)?;
                    finish(tx, &operator_id, &key, RESPONSE_CREATED, &json).await?;
                    Ok(CommandOutcome {
                        value: loan,
                        replayed: false,
                    })
                })
            })
            .await
    }

    async fn return_loan(
        &self,
        operator_id: &str,
        loan_id: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let loan_id = loan_id.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "return", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    let updated = sqlx::query(
                        "UPDATE loans SET returned_at = ?, status = 'returned', \
                         return_operator_id = ? WHERE id = ? AND status = 'active'",
                    )
                    .bind(now.to_rfc3339())
                    .bind(&operator_id)
                    .bind(&loan_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_error)?;
                    if updated.rows_affected() == 0 {
                        return Err(if loan_exists(tx, &loan_id).await? {
                            CommandError::NotActive
                        } else {
                            CommandError::LoanNotFound
                        });
                    }
                    let loan = find_loan(tx, &loan_id)
                        .await?
                        .ok_or(CommandError::LoanNotFound)?;
                    let json = to_json(&loan)?;
                    finish(tx, &operator_id, &key, RESPONSE_OK, &json).await?;
                    Ok(CommandOutcome {
                        value: loan,
                        replayed: false,
                    })
                })
            })
            .await
    }

    async fn reserve(
        &self,
        operator_id: &str,
        book_id: &str,
        holder_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Reservation>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let book_id = book_id.to_string();
        let holder_name = holder_name.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "reserve", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    validate_name(&holder_name, false)?;
                    let book = load_book(tx, &book_id).await?;
                    if !book.active {
                        return Err(CommandError::BookWithdrawn);
                    }
                    if book.available <= 0 {
                        return Err(CommandError::NotAvailable);
                    }
                    let reservation = Reservation {
                        id: Uuid::now_v7().to_string(),
                        book_id: book_id.clone(),
                        holder_name: holder_name.trim().to_string(),
                        reserved_at: now.to_rfc3339(),
                        released_at: None,
                        status: ReservationStatus::Active,
                        operator_id: operator_id.clone(),
                        release_operator_id: None,
                        created_at: now.to_rfc3339(),
                    };
                    insert_reservation(tx, &reservation).await?;
                    let json = to_json(&reservation)?;
                    finish(tx, &operator_id, &key, RESPONSE_CREATED, &json).await?;
                    Ok(CommandOutcome {
                        value: reservation,
                        replayed: false,
                    })
                })
            })
            .await
    }

    async fn release(
        &self,
        operator_id: &str,
        reservation_id: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Reservation>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let reservation_id = reservation_id.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "release", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    let updated = sqlx::query(
                        "UPDATE reservations SET status = 'released', released_at = ?, \
                         release_operator_id = ? WHERE id = ? AND status = 'active'",
                    )
                    .bind(now.to_rfc3339())
                    .bind(&operator_id)
                    .bind(&reservation_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_error)?;
                    if updated.rows_affected() == 0 {
                        return Err(if reservation_exists(tx, &reservation_id).await? {
                            CommandError::NotActive
                        } else {
                            CommandError::ReservationNotFound
                        });
                    }
                    let reservation = find_reservation(tx, &reservation_id)
                        .await?
                        .ok_or(CommandError::ReservationNotFound)?;
                    let json = to_json(&reservation)?;
                    finish(tx, &operator_id, &key, RESPONSE_OK, &json).await?;
                    Ok(CommandOutcome {
                        value: reservation,
                        replayed: false,
                    })
                })
            })
            .await
    }
}

struct BookSnapshot {
    active: bool,
    available: i64,
}

async fn load_book(tx: &mut SqliteConnection, book_id: &str) -> Result<BookSnapshot, CommandError> {
    let row = sqlx::query("SELECT status, available_copies FROM books WHERE id = ?")
        .bind(book_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        .ok_or(CommandError::BookNotFound)?;
    let status: String = row.try_get("status").map_err(db_error)?;
    let available: i64 = row.try_get("available_copies").map_err(db_error)?;
    Ok(BookSnapshot {
        active: status == "active",
        available,
    })
}

async fn insert_loan(tx: &mut SqliteConnection, loan: &Loan) -> Result<(), CommandError> {
    let result = sqlx::query(
        "INSERT INTO loans (id, book_id, borrower_name, borrowed_at, due_at, \
         returned_at, status, operator_id, return_operator_id, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&loan.id)
    .bind(&loan.book_id)
    .bind(&loan.borrower_name)
    .bind(&loan.borrowed_at)
    .bind(&loan.due_at)
    .bind(&loan.returned_at)
    .bind(loan.status.as_str())
    .bind(&loan.operator_id)
    .bind(&loan.return_operator_id)
    .bind(&loan.created_at)
    .execute(&mut *tx)
    .await;
    map_holdings_error(result.map(|_| ()))
}

async fn insert_reservation(
    tx: &mut SqliteConnection,
    reservation: &Reservation,
) -> Result<(), CommandError> {
    let result = sqlx::query(
        "INSERT INTO reservations (id, book_id, holder_name, reserved_at, released_at, \
         status, operator_id, release_operator_id, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
    map_holdings_error(result.map(|_| ()))
}

fn map_holdings_error(result: Result<(), sqlx::Error>) -> Result<(), CommandError> {
    match result {
        Ok(()) => Ok(()),
        Err(sqlx::Error::Database(error))
            if error.message().contains("INVALID_HOLDINGS")
                || error.message().contains("BOOK_NOT_ACTIVE") =>
        {
            Err(CommandError::NotAvailable)
        }
        Err(error) => Err(CommandError::Database(error.to_string())),
    }
}

async fn loan_exists(tx: &mut SqliteConnection, id: &str) -> Result<bool, CommandError> {
    let row = sqlx::query("SELECT 1 FROM loans WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
    Ok(row.is_some())
}

async fn reservation_exists(tx: &mut SqliteConnection, id: &str) -> Result<bool, CommandError> {
    let row = sqlx::query("SELECT 1 FROM reservations WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
    Ok(row.is_some())
}

async fn find_loan(tx: &mut SqliteConnection, id: &str) -> Result<Option<Loan>, CommandError> {
    let row = sqlx::query(
        "SELECT id, book_id, borrower_name, borrowed_at, due_at, returned_at, \
         status, operator_id, return_operator_id, created_at FROM loans WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    row.as_ref()
        .map(loan_repo::row_to_loan)
        .transpose()
        .map_err(|error| CommandError::Database(error.to_string()))
}

async fn find_reservation(
    tx: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Reservation>, CommandError> {
    let row = sqlx::query(
        "SELECT id, book_id, holder_name, reserved_at, released_at, status, \
         operator_id, release_operator_id, created_at FROM reservations WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    row.as_ref()
        .map(reservation_repo::row_to_reservation)
        .transpose()
        .map_err(|error| CommandError::Database(error.to_string()))
}

async fn claim(
    tx: &mut SqliteConnection,
    actor_id: &str,
    key: &str,
    endpoint: &str,
    request_hash: &str,
    now: chrono::DateTime<Utc>,
) -> Result<Option<String>, CommandError> {
    sqlx::query(
        "DELETE FROM command_idempotency WHERE actor_id = ? AND idempotency_key = ? \
         AND expires_at < ?",
    )
    .bind(actor_id)
    .bind(key)
    .bind(now.to_rfc3339())
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    let inserted = sqlx::query(
        "INSERT INTO command_idempotency \
         (actor_id, idempotency_key, endpoint, request_hash, response_status, \
          response_json, created_at, expires_at) \
         VALUES (?, ?, ?, ?, 0, '', ?, ?) ON CONFLICT DO NOTHING",
    )
    .bind(actor_id)
    .bind(key)
    .bind(endpoint)
    .bind(request_hash)
    .bind(now.to_rfc3339())
    .bind((now + Duration::hours(IDEMPOTENCY_TTL_HOURS)).to_rfc3339())
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    if inserted.rows_affected() == 1 {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT request_hash, response_status, response_json FROM command_idempotency \
         WHERE actor_id = ? AND idempotency_key = ?",
    )
    .bind(actor_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?
    .ok_or_else(|| CommandError::Database("幂等记录丢失".to_string()))?;
    let existing_hash: String = row.try_get("request_hash").map_err(db_error)?;
    if existing_hash != request_hash {
        return Err(CommandError::IdempotencyConflict);
    }
    let status: i64 = row.try_get("response_status").map_err(db_error)?;
    if status == 0 {
        return Err(CommandError::IdempotencyInProgress);
    }
    let json: String = row.try_get("response_json").map_err(db_error)?;
    Ok(Some(json))
}

async fn finish(
    tx: &mut SqliteConnection,
    actor_id: &str,
    key: &str,
    status: u16,
    response_json: &str,
) -> Result<(), CommandError> {
    sqlx::query(
        "UPDATE command_idempotency SET response_status = ?, response_json = ? \
         WHERE actor_id = ? AND idempotency_key = ?",
    )
    .bind(i64::from(status))
    .bind(response_json)
    .bind(actor_id)
    .bind(key)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    Ok(())
}

fn validate_name(value: &str, borrower: bool) -> Result<(), CommandError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(if borrower {
            CommandError::InvalidBorrower
        } else {
            CommandError::InvalidHolder
        });
    }
    Ok(())
}

fn to_json<T: Serialize>(value: &T) -> Result<String, CommandError> {
    serde_json::to_string(value).map_err(|error| CommandError::Database(error.to_string()))
}

fn replay<T: DeserializeOwned>(json: String) -> Result<CommandOutcome<T>, CommandError> {
    let value =
        serde_json::from_str(&json).map_err(|error| CommandError::Database(error.to_string()))?;
    Ok(CommandOutcome {
        value,
        replayed: true,
    })
}

fn db_error(error: sqlx::Error) -> CommandError {
    CommandError::Database(error.to_string())
}
