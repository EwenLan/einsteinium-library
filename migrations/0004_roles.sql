-- no-transaction
-- SQLite 不能直接修改 CHECK 约束；关闭外键后重建 users 表。
-- 迁移结束必须重新打开 foreign_keys（连接归还池前）。
PRAGMA foreign_keys = OFF;
BEGIN IMMEDIATE;

CREATE TABLE users_new (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name  TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('admin', 'librarian', 'book_manager', 'reader')),
    status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    last_login_at TEXT
);

INSERT INTO users_new (
    id, username, display_name, password_hash, role, status,
    created_at, updated_at, last_login_at
)
SELECT id, username, display_name, password_hash, role, status,
       created_at, updated_at, last_login_at
FROM users;

DROP TABLE users;
ALTER TABLE users_new RENAME TO users;
CREATE INDEX IF NOT EXISTS idx_users_role_status ON users (role, status);

COMMIT;
PRAGMA foreign_keys = ON;
