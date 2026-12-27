use std::sync::Arc;

use async_trait::async_trait;
use chrono::Duration;
use elib_app::{Clock, CommandError, CommandOutcome, ImmediateCommands};
use elib_domain::{Loan, LoanStatus, Reservation, ReservationStatus};
use sqlx::Row;
use uuid::Uuid;

use crate::immediate_support::{
    claim, db_error, find_loan, find_reservation, finish, insert_loan, insert_reservation,
    load_book, load_book_by_isbn, loan_exists, mark_item_available, mark_item_borrowed, replay,
    reservation_exists, select_available_item, to_json, uncoded_active_exists, validate_name,
};
use crate::{Database, DbError, WritePriority};

const LOAN_DAYS: i64 = 30;
pub(crate) const MAX_NAME_CHARS: usize = 64;
pub(crate) const IDEMPOTENCY_TTL_HOURS: i64 = 24;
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
                    let item = select_available_item(tx, &book_id, false)
                        .await?
                        .ok_or(CommandError::NotAvailable)?;
                    if !item.coded && uncoded_active_exists(tx, &book_id, &borrower_name).await? {
                        return Err(CommandError::UncodedAlreadyBorrowed);
                    }
                    let loan = Loan {
                        id: Uuid::now_v7().to_string(),
                        book_id: book_id.clone(),
                        item_id: Some(item.id.clone()),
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
                    mark_item_borrowed(tx, &item.id, &now.to_rfc3339()).await?;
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

    async fn borrow_uncoded(
        &self,
        operator_id: &str,
        isbn13: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let isbn13 = isbn13.to_string();
        let borrower_name = borrower_name.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "borrow_uncoded", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    validate_name(&borrower_name, true)?;
                    let book = load_book_by_isbn(tx, &isbn13).await?;
                    if !book.active {
                        return Err(CommandError::BookWithdrawn);
                    }
                    if uncoded_active_exists(tx, &book.id, &borrower_name).await? {
                        return Err(CommandError::UncodedAlreadyBorrowed);
                    }
                    if book.available <= 0 {
                        return Err(CommandError::NotAvailable);
                    }
                    let item = select_available_item(tx, &book.id, true)
                        .await?
                        .ok_or(CommandError::NoUncodedCopy)?;
                    let loan = Loan {
                        id: Uuid::now_v7().to_string(),
                        book_id: book.id.clone(),
                        item_id: Some(item.id.clone()),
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
                    mark_item_borrowed(tx, &item.id, &now.to_rfc3339()).await?;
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

    async fn return_uncoded(
        &self,
        operator_id: &str,
        isbn13: &str,
        borrower_name: &str,
        idempotency_key: &str,
        request_hash: &str,
    ) -> Result<CommandOutcome<Loan>, CommandError> {
        let now = self.clock.now();
        let operator_id = operator_id.to_string();
        let isbn13 = isbn13.to_string();
        let borrower_name = borrower_name.to_string();
        let key = idempotency_key.to_string();
        let hash = request_hash.to_string();
        self.db
            .write_transaction_with_priority(WritePriority::Immediate, move |tx| {
                Box::pin(async move {
                    if let Some(replayed) =
                        claim(tx, &operator_id, &key, "return_uncoded", &hash, now).await?
                    {
                        return replay(replayed);
                    }
                    validate_name(&borrower_name, true)?;
                    let book = load_book_by_isbn(tx, &isbn13).await?;
                    let row = sqlx::query(
                        "SELECT l.id, l.item_id FROM loans l JOIN items i ON i.id = l.item_id \
                         WHERE l.book_id = ? AND l.borrower_name = ? COLLATE NOCASE \
                         AND l.status = 'active' \
                         ORDER BY l.due_at ASC, l.borrowed_at ASC, l.id ASC LIMIT 1",
                    )
                    .bind(&book.id)
                    .bind(borrower_name.trim())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(db_error)?
                    .ok_or(CommandError::UncodedLoanNotFound)?;
                    let loan_id: String = row.try_get("id").map_err(db_error)?;
                    let item_id: Option<String> = row.try_get("item_id").map_err(db_error)?;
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
                        return Err(CommandError::NotActive);
                    }
                    if let Some(item_id) = item_id {
                        mark_item_available(tx, &item_id, &now.to_rfc3339()).await?;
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
                    if let Some(item_id) = &loan.item_id {
                        mark_item_available(tx, item_id, &now.to_rfc3339()).await?;
                    }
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
