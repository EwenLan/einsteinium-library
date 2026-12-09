//! 基础设施层：SQLite 缓存、HTTP 书目 Provider、封面抓取。

pub mod argon2_hasher;
pub mod book_repo;
pub mod cover;
pub mod douban;
pub mod google_books;
pub mod loan_repo;
pub mod open_library;
pub mod reservation_repo;
pub mod session_repo;
pub mod sqlite_cache;
pub mod user_repo;
mod util;

use chrono::{DateTime, Utc};
use elib_app::Clock;

pub use argon2_hasher::Argon2PasswordHasher;
pub use book_repo::SqliteBookRepository;
pub use cover::CoverService;
pub use douban::DoubanProvider;
pub use google_books::GoogleBooksProvider;
pub use loan_repo::SqliteLoanRepository;
pub use open_library::OpenLibraryProvider;
pub use reservation_repo::SqliteReservationRepository;
pub use session_repo::SqliteSessionRepository;
pub use sqlite_cache::SqliteMetadataCache;
pub use user_repo::SqliteUserRepository;

/// 生产时钟；测试可替换为固定时钟。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
