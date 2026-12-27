use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoanStatus {
    Active,
    Returned,
}

impl LoanStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Returned => "returned",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    pub id: String,
    pub book_id: String,
    pub item_id: Option<String>,
    pub borrower_name: String,
    pub borrowed_at: String,
    pub due_at: String,
    pub returned_at: Option<String>,
    pub status: LoanStatus,
    pub operator_id: String,
    pub return_operator_id: Option<String>,
    pub created_at: String,
}
