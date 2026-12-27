use async_trait::async_trait;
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
    async fn list_active(&self) -> Result<Vec<Loan>, LoanRepositoryError> {
        let rows = sqlx::query(
            r#"
            SELECT id, book_id, item_id, borrower_name, borrowed_at, due_at, returned_at,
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
        item_id: row.try_get("item_id").map_err(db_error)?,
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
