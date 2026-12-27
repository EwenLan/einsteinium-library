-- 馆藏从“书目计数”升级为具体馆藏册；本版本不兼容旧数据，旧库需删除重建。
CREATE TABLE IF NOT EXISTS items (
    id          TEXT PRIMARY KEY,
    book_id     TEXT NOT NULL REFERENCES books(id),
    item_code   TEXT,
    status      TEXT NOT NULL DEFAULT 'available'
                    CHECK (status IN ('available', 'borrowed', 'withdrawn')),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS ux_items_item_code ON items(item_code);
CREATE INDEX IF NOT EXISTS idx_items_book_status ON items(book_id, status);

ALTER TABLE loans ADD COLUMN item_id TEXT REFERENCES items(id);
CREATE UNIQUE INDEX IF NOT EXISTS ux_loans_active_item
    ON loans(item_id) WHERE status = 'active' AND item_id IS NOT NULL;

ALTER TABLE users ADD COLUMN user_code TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS ux_users_user_code ON users(user_code);
