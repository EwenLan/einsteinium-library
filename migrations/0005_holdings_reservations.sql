ALTER TABLE books ADD COLUMN status TEXT NOT NULL DEFAULT 'active'
    CHECK (status IN ('active', 'withdrawn'));
ALTER TABLE books ADD COLUMN total_copies INTEGER NOT NULL DEFAULT 1;
ALTER TABLE books ADD COLUMN borrowed_copies INTEGER NOT NULL DEFAULT 0;
ALTER TABLE books ADD COLUMN available_copies INTEGER NOT NULL DEFAULT 1;
ALTER TABLE books ADD COLUMN reserved_copies INTEGER NOT NULL DEFAULT 0;

-- 同一书目现在可以有多册在借；移除旧的“一本书只能有一条 active 借阅”限制。
DROP INDEX IF EXISTS ux_loans_active_book;
CREATE INDEX IF NOT EXISTS idx_loans_book_status ON loans (book_id, status);

-- 用现有 active 借阅回填计数。
UPDATE books
SET borrowed_copies = (
    SELECT COUNT(*) FROM loans l
    WHERE l.book_id = books.id AND l.status = 'active'
);
UPDATE books
SET available_copies = total_copies - borrowed_copies - reserved_copies;

CREATE TABLE IF NOT EXISTS reservations (
    id                  TEXT PRIMARY KEY,
    book_id             TEXT NOT NULL REFERENCES books(id),
    holder_name         TEXT NOT NULL,
    reserved_at         TEXT NOT NULL,
    released_at         TEXT,
    status              TEXT NOT NULL DEFAULT 'active'
                            CHECK (status IN ('active', 'released')),
    operator_id         TEXT NOT NULL REFERENCES users(id),
    release_operator_id TEXT REFERENCES users(id),
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_reservations_book_status
    ON reservations (book_id, status);
CREATE INDEX IF NOT EXISTS idx_reservations_status
    ON reservations (status, reserved_at);

-- 计数不变量：total = available + borrowed + reserved，且都不能为负。
CREATE TRIGGER IF NOT EXISTS trg_books_holdings_guard
BEFORE UPDATE OF total_copies, borrowed_copies, available_copies, reserved_copies ON books
WHEN NEW.total_copies < 0
  OR NEW.borrowed_copies < 0
  OR NEW.available_copies < 0
  OR NEW.reserved_copies < 0
  OR NEW.available_copies + NEW.borrowed_copies + NEW.reserved_copies <> NEW.total_copies
BEGIN
    SELECT RAISE(ABORT, 'INVALID_HOLDINGS');
END;

CREATE TRIGGER IF NOT EXISTS trg_loans_after_insert
AFTER INSERT ON loans
WHEN NEW.status = 'active'
BEGIN
    SELECT RAISE(ABORT, 'BOOK_NOT_ACTIVE')
    WHERE (SELECT status FROM books WHERE id = NEW.book_id) <> 'active';
    UPDATE books
    SET borrowed_copies = borrowed_copies + 1,
        available_copies = available_copies - 1,
        updated_at = NEW.created_at
    WHERE id = NEW.book_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_loans_after_return
AFTER UPDATE OF status ON loans
WHEN OLD.status = 'active' AND NEW.status = 'returned'
BEGIN
    UPDATE books
    SET borrowed_copies = borrowed_copies - 1,
        available_copies = available_copies + 1,
        updated_at = COALESCE(NEW.returned_at, NEW.created_at)
    WHERE id = OLD.book_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_reservations_after_insert
AFTER INSERT ON reservations
WHEN NEW.status = 'active'
BEGIN
    SELECT RAISE(ABORT, 'BOOK_NOT_ACTIVE')
    WHERE (SELECT status FROM books WHERE id = NEW.book_id) <> 'active';
    UPDATE books
    SET reserved_copies = reserved_copies + 1,
        available_copies = available_copies - 1,
        updated_at = NEW.created_at
    WHERE id = NEW.book_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_reservations_after_release
AFTER UPDATE OF status ON reservations
WHEN OLD.status = 'active' AND NEW.status = 'released'
BEGIN
    UPDATE books
    SET reserved_copies = reserved_copies - 1,
        available_copies = available_copies + 1,
        updated_at = COALESCE(NEW.released_at, NEW.created_at)
    WHERE id = OLD.book_id;
END;
