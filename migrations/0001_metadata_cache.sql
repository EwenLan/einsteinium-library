CREATE TABLE IF NOT EXISTS metadata_cache (
    isbn13     TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    source     TEXT NOT NULL,
    fetched_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_metadata_cache_fetched
    ON metadata_cache (fetched_at);
