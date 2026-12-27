use chrono::{Duration, Utc};
use elib_app::{CommandError, CommandOutcome};
use elib_domain::{Loan, Reservation};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::{Row, SqliteConnection};

use crate::immediate_commands::{IDEMPOTENCY_TTL_HOURS, MAX_NAME_CHARS};
use crate::{loan_repo, reservation_repo};

pub(crate) struct BookSnapshot {
    pub(crate) id: String,
    pub(crate) active: bool,
    pub(crate) available: i64,
}

pub(crate) async fn load_book(
    tx: &mut SqliteConnection,
    book_id: &str,
) -> Result<BookSnapshot, CommandError> {
    let row = sqlx::query("SELECT id, status, available_copies FROM books WHERE id = ?")
        .bind(book_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        .ok_or(CommandError::BookNotFound)?;
    let status: String = row.try_get("status").map_err(db_error)?;
    let available: i64 = row.try_get("available_copies").map_err(db_error)?;
    Ok(BookSnapshot {
        id: row.try_get("id").map_err(db_error)?,
        active: status == "active",
        available,
    })
}

pub(crate) async fn insert_loan(
    tx: &mut SqliteConnection,
    loan: &Loan,
) -> Result<(), CommandError> {
    let result = sqlx::query(
        "INSERT INTO loans (id, book_id, item_id, borrower_name, borrowed_at, due_at, \
         returned_at, status, operator_id, return_operator_id, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&loan.id)
    .bind(&loan.book_id)
    .bind(&loan.item_id)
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

pub(crate) async fn insert_reservation(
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

pub(crate) fn map_holdings_error(result: Result<(), sqlx::Error>) -> Result<(), CommandError> {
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

pub(crate) async fn loan_exists(tx: &mut SqliteConnection, id: &str) -> Result<bool, CommandError> {
    let row = sqlx::query("SELECT 1 FROM loans WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
    Ok(row.is_some())
}

pub(crate) async fn reservation_exists(
    tx: &mut SqliteConnection,
    id: &str,
) -> Result<bool, CommandError> {
    let row = sqlx::query("SELECT 1 FROM reservations WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
    Ok(row.is_some())
}

pub(crate) async fn find_loan(
    tx: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Loan>, CommandError> {
    let row = sqlx::query(
        "SELECT id, book_id, item_id, borrower_name, borrowed_at, due_at, returned_at, \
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

pub(crate) async fn find_reservation(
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

pub(crate) async fn claim(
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

pub(crate) async fn finish(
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

pub(crate) fn validate_name(value: &str, borrower: bool) -> Result<(), CommandError> {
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

pub(crate) fn to_json<T: Serialize>(value: &T) -> Result<String, CommandError> {
    serde_json::to_string(value).map_err(|error| CommandError::Database(error.to_string()))
}

pub(crate) fn replay<T: DeserializeOwned>(json: String) -> Result<CommandOutcome<T>, CommandError> {
    let value =
        serde_json::from_str(&json).map_err(|error| CommandError::Database(error.to_string()))?;
    Ok(CommandOutcome {
        value,
        replayed: true,
    })
}

pub(crate) struct ItemChoice {
    pub(crate) id: String,
    pub(crate) coded: bool,
}

pub(crate) async fn load_book_by_isbn(
    tx: &mut SqliteConnection,
    isbn13: &str,
) -> Result<BookSnapshot, CommandError> {
    let row = sqlx::query("SELECT id, status, available_copies FROM books WHERE isbn13 = ?")
        .bind(isbn13)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        .ok_or(CommandError::BookNotFound)?;
    snapshot(row)
}

fn snapshot(row: sqlx::sqlite::SqliteRow) -> Result<BookSnapshot, CommandError> {
    let status: String = row.try_get("status").map_err(db_error)?;
    let available: i64 = row.try_get("available_copies").map_err(db_error)?;
    Ok(BookSnapshot {
        id: row.try_get("id").map_err(db_error)?,
        active: status == "active",
        available,
    })
}

pub(crate) async fn select_available_item(
    tx: &mut SqliteConnection,
    book_id: &str,
    uncoded_only: bool,
) -> Result<Option<ItemChoice>, CommandError> {
    let sql = if uncoded_only {
        "SELECT id, item_code FROM items WHERE book_id = ? AND status = 'available' \
         AND item_code IS NULL ORDER BY created_at ASC, id ASC LIMIT 1"
    } else {
        "SELECT id, item_code FROM items WHERE book_id = ? AND status = 'available' \
         ORDER BY created_at ASC, id ASC LIMIT 1"
    };
    let row = sqlx::query(sql)
        .bind(book_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
    row.map(|row| {
        let code: Option<String> = row.try_get("item_code").map_err(db_error)?;
        Ok(ItemChoice {
            id: row.try_get("id").map_err(db_error)?,
            coded: code.is_some(),
        })
    })
    .transpose()
}

pub(crate) async fn uncoded_active_exists(
    tx: &mut SqliteConnection,
    book_id: &str,
    borrower_name: &str,
) -> Result<bool, CommandError> {
    let row = sqlx::query(
        "SELECT 1 FROM loans l JOIN items i ON i.id = l.item_id \
         WHERE l.book_id = ? AND l.borrower_name = ? COLLATE NOCASE \
         AND l.status = 'active' AND i.item_code IS NULL LIMIT 1",
    )
    .bind(book_id)
    .bind(borrower_name.trim())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    Ok(row.is_some())
}

pub(crate) async fn mark_item_borrowed(
    tx: &mut SqliteConnection,
    item_id: &str,
    now: &str,
) -> Result<(), CommandError> {
    let updated = sqlx::query(
        "UPDATE items SET status = 'borrowed', updated_at = ? \
         WHERE id = ? AND status = 'available'",
    )
    .bind(now)
    .bind(item_id)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    if updated.rows_affected() != 1 {
        return Err(CommandError::NotAvailable);
    }
    Ok(())
}

pub(crate) async fn mark_item_available(
    tx: &mut SqliteConnection,
    item_id: &str,
    now: &str,
) -> Result<(), CommandError> {
    sqlx::query("UPDATE items SET status = 'available', updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(item_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    Ok(())
}

pub(crate) fn db_error(error: sqlx::Error) -> CommandError {
    CommandError::Database(error.to_string())
}
