use async_trait::async_trait;
use chrono::{DateTime, Utc};
use elib_app::{LoanRepository, LoanRepositoryError};
use elib_domain::{Loan, LoanStatus};
use sqlx::{Row, sqlite::SqliteRow};

use crate::Database;

#[derive(Clone)]
pub struct SqliteLoanRepository {
    db: Database,
}

impl SqliteLoanRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

#[async_trait]
impl LoanRepository for SqliteLoanRepository {
    async fn create(&self, loan: &Loan) -> Result<(), LoanRepositoryError> {
        let loan = loan.clone();
        self.db
            .write_transaction::<(), LoanRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        INSERT INTO loans (
                            id, book_id, borrower_name, borrowed_at, due_at, returned_at,
                            status, operator_id, return_operator_id, created_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                        "#,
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

                    match result {
                        Ok(_) => Ok(()),
                        Err(sqlx::Error::Database(error))
                            if error.message().contains("INVALID_HOLDINGS")
                                || error.message().contains("BOOK_NOT_ACTIVE") =>
                        {
                            Err(LoanRepositoryError::NoAvailableCopy)
                        }
                        Err(error) => Err(LoanRepositoryError::Database(error.to_string())),
                    }
                })
            })
            .await
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<Loan>, LoanRepositoryError> {
        let row = sqlx::query(
            r#"
            SELECT id, book_id, borrower_name, borrowed_at, due_at, returned_at,
                   status, operator_id, return_operator_id, created_at
            FROM loans
            WHERE id = ?
            "#,
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(db_error)?;

        row.as_ref().map(row_to_loan).transpose()
    }

    async fn mark_returned(
        &self,
        id: &str,
        returned_at: DateTime<Utc>,
        operator_id: &str,
    ) -> Result<bool, LoanRepositoryError> {
        let id = id.to_string();
        let operator_id = operator_id.to_string();
        self.db
            .write_transaction::<bool, LoanRepositoryError, _>(move |tx| {
                Box::pin(async move {
                    let result = sqlx::query(
                        r#"
                        UPDATE loans
                        SET returned_at = ?, status = 'returned', return_operator_id = ?
                        WHERE id = ? AND status = 'active'
                        "#,
                    )
                    .bind(returned_at.to_rfc3339())
                    .bind(&operator_id)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| LoanRepositoryError::Database(error.to_string()))?;
                    Ok(result.rows_affected() == 1)
                })
            })
            .await
    }

    async fn list_active(&self) -> Result<Vec<Loan>, LoanRepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, book_id, borrower_name, borrowed_at, due_at, returned_at,
                   status, operator_id, return_operator_id, created_at
            FROM loans
            WHERE status = 'active'
            ORDER BY borrowed_at DESC
            "#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(db_error)?;

        rows.iter().map(row_to_loan).collect()
    }
}

pub(crate) fn row_to_loan(row: &SqliteRow) -> Result<Loan, LoanRepositoryError> {
    let status_raw: String = row.try_get("status").map_err(db_error)?;
    let status = match status_raw.as_str() {
        "active" => LoanStatus::Active,
        "returned" => LoanStatus::Returned,
        other => {
            return Err(LoanRepositoryError::Database(format!(
                "未知借阅状态: {other}"
            )));
        }
    };

    Ok(Loan {
        id: row.try_get("id").map_err(db_error)?,
        book_id: row.try_get("book_id").map_err(db_error)?,
        borrower_name: row.try_get("borrower_name").map_err(db_error)?,
        borrowed_at: row.try_get("borrowed_at").map_err(db_error)?,
        due_at: row.try_get("due_at").map_err(db_error)?,
        returned_at: row.try_get("returned_at").map_err(db_error)?,
        status,
        operator_id: row.try_get("operator_id").map_err(db_error)?,
        return_operator_id: row.try_get("return_operator_id").map_err(db_error)?,
        created_at: row.try_get("created_at").map_err(db_error)?,
    })
}

fn db_error(error: sqlx::Error) -> LoanRepositoryError {
    LoanRepositoryError::Database(error.to_string())
}
