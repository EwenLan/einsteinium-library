//! 领域层：不依赖任何 I/O、框架或运行时。

pub mod book;
pub mod catalog;
pub mod code;
pub mod error;
pub mod isbn;
pub mod loan;
pub mod reservation;
pub mod user;

pub use book::BookMetadata;
pub use catalog::{Book, BookStatus};
pub use error::DomainError;
pub use isbn::{is_valid_isbn10, is_valid_isbn13, normalize_isbn};
pub use loan::{Loan, LoanStatus};
pub use reservation::{Reservation, ReservationStatus};
pub use user::{Role, User, UserStatus};
