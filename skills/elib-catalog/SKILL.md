---
name: elib-catalog
description: Query and maintain Einsteinium Library catalog records through the elib-catalog MCP server. Use for book search, ISBN acquisition, copy-count changes, metadata/tag edits, and tag lookup. Never use for account management, checkout, return, or reservations.
---

# Einsteinium Library Catalog Skill

This skill talks to the `elib-mcp` stdio MCP server. The server is intentionally
limited to catalog work.

## Allowed operations

- Search books by keyword or type tag.
- Read a book by ID or ISBN.
- Acquire a new book from an ISBN.
- Add copies to an existing book.
- Edit title, subtitle, authors, publisher, year, pages, price, summary, and tags.
- List known type tags.

## Forbidden operations

The MCP server exposes **no** tools for:

- creating/editing/deleting accounts;
- borrowing, returning, or reserving books;
- changing loan or reservation state.

Do not try to perform those operations through SQL or by calling the HTTP API
with an MCP service identity. Use the desktop UI with the appropriate tag.

## MCP server

Register a stdio MCP server in Harness (or any MCP client) with:

```json
{
  "mcpServers": {
    "elib-catalog": {
      "command": "cargo",
      "args": ["run", "--quiet", "-p", "elib-mcp", "--", "--config", "config.toml"],
      "cwd": "/Users/ewenlan/Projects/einsteinium-library"
    }
  }
}
```

Build once for lower startup latency:

```bash
cargo build -p elib-mcp
# then command: target/debug/elib-mcp, args: ["--config","config.toml"]
```

The server reads `config.toml`, opens the same SQLite database, and runs the
same migrations. It never starts an HTTP listener.

## Tool workflow

1. `search_books` with `query` and/or exact `tag`.
2. `get_book` with `id` or `isbn` before editing.
3. `create_book_from_isbn` for a new ISBN. It returns
   `{created, copies_added, book}`. If `created=false`, the book already exists;
   do not create a duplicate—use `add_book_copies` or `update_book`.
4. `add_book_copies` to increase the count by an explicit `count`.
5. `update_book` to edit metadata/tags. Tags are free-form strings such as
   `数学`, `概率`, `科幻`, `冒险`.
6. `list_tags` to discover existing tag vocabulary.

## Notes

- Counts are maintained by SQLite triggers. Do not write count columns directly.
- `BOOK_NOT_AVAILABLE`/loan operations are outside this server.
- Prefer tags already in `list_tags` to keep search facets clean.
- The MCP server is a trusted local process; do not expose its stdio transport
  over the network.
