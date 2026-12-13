#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use chrono::{DateTime, TimeZone, Utc};
    use elib_app::{Clock, CommandError, ImmediateCommands};

    use crate::{Database, DatabaseOptions, SqliteImmediateCommands};

    struct FixedClock(DateTime<Utc>);

    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    async fn test_db(name: &str) -> (Database, PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("commands-{name}-{}-{stamp}", std::process::id()));
        let db = Database::open(DatabaseOptions::new(dir.join("elib.db")))
            .await
            .expect("open db");
        sqlx::query(
            "INSERT INTO users (id, username, display_name, password_hash, role, status, \
             created_at, updated_at) VALUES ('u1', 'u1', 'User', 'hash', 'admin', 'active', \
             '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(db.pool())
        .await
        .expect("user");
        for (id, isbn, title) in [
            ("b1", "9780306406157", "Book One"),
            ("b2", "9783161484100", "Book Two"),
        ] {
            sqlx::query(
                "INSERT INTO books (id, isbn13, title, authors_json, source, created_at, \
                 updated_at, total_copies, available_copies) \
                 VALUES (?, ?, ?, '[]', 'test', '2026-01-01T00:00:00Z', \
                 '2026-01-01T00:00:00Z', 1, 1)",
            )
            .bind(id)
            .bind(isbn)
            .bind(title)
            .execute(db.pool())
            .await
            .expect("book");
        }
        (db, dir)
    }

    fn commands(db: &Database) -> SqliteImmediateCommands {
        let now = Utc.with_ymd_and_hms(2026, 12, 13, 12, 0, 0).unwrap();
        SqliteImmediateCommands::new(db.clone(), Arc::new(FixedClock(now)))
    }

    #[tokio::test]
    async fn borrow_same_key_replays_once() {
        let (db, dir) = test_db("borrow-replay").await;
        let command = commands(&db);
        let first = command
            .borrow("u1", "b1", "Alice", "key-1", "hash-1")
            .await
            .expect("borrow");
        let second = command
            .borrow("u1", "b1", "Alice", "key-1", "hash-1")
            .await
            .expect("replay");
        assert!(!first.replayed);
        assert!(second.replayed);
        assert_eq!(first.value.id, second.value.id);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM loans")
            .fetch_one(db.pool())
            .await
            .expect("count");
        assert_eq!(count, 1);
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn same_key_different_body_conflicts() {
        let (db, dir) = test_db("conflict").await;
        let command = commands(&db);
        command
            .borrow("u1", "b1", "Alice", "key-1", "hash-1")
            .await
            .expect("borrow");
        let error = command
            .borrow("u1", "b1", "Bob", "key-1", "hash-2")
            .await
            .expect_err("conflict");
        assert!(matches!(error, CommandError::IdempotencyConflict));
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn return_and_reserve_are_atomic_commands() {
        let (db, dir) = test_db("flow").await;
        let command = commands(&db);
        let loan = command
            .borrow("u1", "b1", "Alice", "borrow-1", "h1")
            .await
            .expect("borrow")
            .value;
        let returned = command
            .return_loan("u1", &loan.id, "return-1", "h2")
            .await
            .expect("return")
            .value;
        assert_eq!(returned.status.as_str(), "returned");
        let replay = command
            .return_loan("u1", &loan.id, "return-1", "h2")
            .await
            .expect("replay return");
        assert!(replay.replayed);

        let reserved = command
            .reserve("u1", "b2", "Bob", "reserve-1", "h3")
            .await
            .expect("reserve")
            .value;
        let released = command
            .release("u1", &reserved.id, "release-1", "h4")
            .await
            .expect("release")
            .value;
        assert_eq!(released.status.as_str(), "released");
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
