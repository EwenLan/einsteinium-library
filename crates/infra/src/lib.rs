//! 基础设施层：SQLite 缓存、HTTP 书目 Provider、封面抓取。

pub mod argon2_hasher;
pub mod cover;
pub mod douban;
pub mod google_books;
pub mod open_library;
mod util;

use chrono::{DateTime, Utc};
use elib_app::Clock;

pub use argon2_hasher::Argon2PasswordHasher;
pub use cover::CoverService;
pub use douban::DoubanProvider;
pub use google_books::GoogleBooksProvider;
pub use open_library::OpenLibraryProvider;

/// 生产时钟；测试可替换为固定时钟。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
