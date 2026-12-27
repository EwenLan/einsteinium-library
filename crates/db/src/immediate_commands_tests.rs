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
            sqlx::query(
                "INSERT INTO items (id, book_id, item_code, status, created_at, updated_at) \
                 VALUES (?, ?, NULL, 'available', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .bind(format!("{id}-item"))
            .bind(id)
            .execute(db.pool())
            .await
            .expect("item");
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

    #[tokio::test]
    async fn uncoded_borrow_is_once_per_reader_and_book() {
        let (db, dir) = test_db("uncoded-once").await;
        sqlx::query(
            "INSERT INTO items (id, book_id, item_code, status, created_at, updated_at) \
             VALUES ('b1-item-2', 'b1', NULL, 'available', \
             '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(db.pool())
        .await
        .expect("second item");
        sqlx::query("UPDATE books SET total_copies = 2, available_copies = 2 WHERE id = 'b1'")
            .execute(db.pool())
            .await
            .expect("counts");
        let command = commands(&db);
        let first = command
            .borrow_uncoded("u1", "9780306406157", "Alice", "k1", "h1")
            .await
            .expect("first");
        assert!(first.value.item_id.is_some());
        let duplicate = command
            .borrow_uncoded("u1", "9780306406157", "Alice", "k2", "h2")
            .await
            .expect_err("duplicate uncoded");
        assert!(matches!(duplicate, CommandError::UncodedAlreadyBorrowed));
        command
            .borrow_uncoded("u1", "9780306406157", "Bob", "k3", "h3")
            .await
            .expect("other reader");

        let borrowed: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM items WHERE book_id = 'b1' AND status = 'borrowed'",
        )
        .fetch_one(db.pool())
        .await
        .expect("borrowed items");
        assert_eq!(borrowed, 2);
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn uncoded_return_changes_only_earliest_loan() {
        let (db, dir) = test_db("uncoded-earliest").await;
        sqlx::query(
            "INSERT INTO items (id, book_id, item_code, status, created_at, updated_at) \
             VALUES ('b1-item-2', 'b1', NULL, 'available', \
             '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(db.pool())
        .await
        .expect("second item");
        sqlx::query("UPDATE books SET total_copies = 2, available_copies = 2 WHERE id = 'b1'")
            .execute(db.pool())
            .await
            .expect("counts");
        let command = commands(&db);
        let first = command
            .borrow_uncoded("u1", "9780306406157", "Alice", "k1", "h1")
            .await
            .expect("first")
            .value;
        // 直接构造同一读者同一书目的第二条无编码借阅，模拟多册馆藏。
        sqlx::query(
            "INSERT INTO loans (id, book_id, item_id, borrower_name, borrowed_at, due_at, \
             returned_at, status, operator_id, return_operator_id, created_at) \
             VALUES ('early', 'b1', 'b1-item-2', 'Alice', '2026-12-01T00:00:00Z', \
             '2026-12-02T00:00:00Z', NULL, 'active', 'u1', NULL, \
             '2026-12-01T00:00:00Z')",
        )
        .execute(db.pool())
        .await
        .expect("second loan");
        sqlx::query("UPDATE items SET status = 'borrowed' WHERE id = 'b1-item-2'")
            .execute(db.pool())
            .await
            .expect("second item borrowed");

        let returned = command
            .return_uncoded("u1", "9780306406157", "Alice", "return-1", "h2")
            .await
            .expect("return")
            .value;
        assert_eq!(returned.id, "early");
        assert_eq!(returned.status.as_str(), "returned");

        let active: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM loans WHERE book_id = 'b1' AND borrower_name = 'Alice' \
             AND status = 'active'",
        )
        .fetch_one(db.pool())
        .await
        .expect("active count");
        assert_eq!(active, 1);
        assert_ne!(returned.id, first.id);
        let available: String =
            sqlx::query_scalar("SELECT status FROM items WHERE id = 'b1-item-2'")
                .fetch_one(db.pool())
                .await
                .expect("item status");
        assert_eq!(available, "available");
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
