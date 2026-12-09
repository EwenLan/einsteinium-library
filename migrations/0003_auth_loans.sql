CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name  TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('admin', 'librarian')),
    status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    last_login_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_users_role_status ON users (role, status);

CREATE TABLE IF NOT EXISTS sessions (
    id           TEXT PRIMARY KEY,
    user_id      TEXT NOT NULL REFERENCES users(id),
    token_hash   TEXT NOT NULL UNIQUE,
    csrf_token   TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    expires_at   TEXT NOT NULL,
    ip           TEXT,
    user_agent   TEXT
);

CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions (user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions (expires_at);

CREATE TABLE IF NOT EXISTS loans (
    id                TEXT PRIMARY KEY,
    book_id           TEXT NOT NULL REFERENCES books(id),
    borrower_name     TEXT NOT NULL,
    borrowed_at       TEXT NOT NULL,
    due_at            TEXT NOT NULL,
    returned_at       TEXT,
    status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'returned')),
    operator_id       TEXT NOT NULL REFERENCES users(id),
    return_operator_id TEXT REFERENCES users(id),
    created_at        TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_loans_book_status ON loans (book_id, status);
CREATE INDEX IF NOT EXISTS idx_loans_due ON loans (status, due_at);
CREATE UNIQUE INDEX IF NOT EXISTS ux_loans_active_book ON loans (book_id) WHERE status = 'active';

CREATE TABLE IF NOT EXISTS audit_logs (
    id            TEXT PRIMARY KEY,
    occurred_at   TEXT NOT NULL,
    actor_user_id TEXT,
    action        TEXT NOT NULL,
    entity_type   TEXT,
    entity_id     TEXT,
    detail_json   TEXT
);

CREATE INDEX IF NOT EXISTS idx_audit_occurred ON audit_logs (occurred_at DESC);
