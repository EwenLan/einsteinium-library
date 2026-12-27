#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use elib_app::BookRepository;
    use elib_domain::{Book, BookMetadata};

    use crate::{Database, DatabaseOptions, SqliteBookRepository};

    async fn test_db(name: &str) -> (Database, PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/elib-test-tmp")
            .join(format!("items-{name}-{}-{stamp}", std::process::id()));
        let db = Database::open(DatabaseOptions::new(dir.join("elib.db")))
            .await
            .expect("open db");
        (db, dir)
    }

    #[tokio::test]
    async fn insert_and_copy_changes_create_item_rows() {
        let (db, dir) = test_db("copies").await;
        let repo = SqliteBookRepository::new(db.clone());
        let book = Book::from_metadata(
            "b1".into(),
            BookMetadata::new("9780132350884", "Clean Code", "test"),
            "2026-12-01T00:00:00Z".into(),
        );
        repo.insert(&book).await.expect("insert");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE book_id = 'b1'")
            .fetch_one(db.pool())
            .await
            .expect("count");
        assert_eq!(count, 1);

        repo.add_copy("b1", "2026-12-02T00:00:00Z")
            .await
            .expect("add copy");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE book_id = 'b1'")
            .fetch_one(db.pool())
            .await
            .expect("count");
        assert_eq!(count, 2);

        assert!(
            repo.remove_copy("b1", "2026-12-03T00:00:00Z")
                .await
                .expect("remove")
        );
        let available: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM items WHERE book_id = 'b1' AND status = 'available'",
        )
        .fetch_one(db.pool())
        .await
        .expect("available");
        assert_eq!(available, 1);
        db.close().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
