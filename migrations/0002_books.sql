CREATE TABLE IF NOT EXISTS books (
    id             TEXT PRIMARY KEY,
    isbn13         TEXT NOT NULL UNIQUE,
    title          TEXT NOT NULL,
    subtitle       TEXT,
    authors_json   TEXT NOT NULL DEFAULT '[]',
    publisher      TEXT,
    published_year INTEGER,
    pages          INTEGER,
    price          TEXT,
    summary        TEXT,
    cover_url      TEXT,
    source         TEXT NOT NULL,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_books_created_at ON books (created_at DESC);
