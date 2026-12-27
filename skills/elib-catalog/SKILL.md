---
name: elib-catalog
description: Query and maintain Einsteinium Library catalog records through the elib-catalog MCP server. Use for book search, ISBN acquisition, copy-count changes, metadata/tag edits, and tag lookup. Never use for account management, checkout, return, or reservations.
---

# Einsteinium Library Catalog Skill

This skill talks to the `elib-catalog` MCP HTTP endpoint on `elib serve`. The
server is intentionally limited to catalog work.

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

Register an HTTP MCP server in Harness (or any MCP client) with:

```json
{
  "mcpServers": {
    "elib-catalog": {
      "type": "http",
      "url": "https://<host>:8443/mcp",
      "headers": {
        "Authorization": "Bearer <ELIB_MCP_TOKEN>"
      }
    }
  }
}
```

The server is part of `elib serve`; it uses the existing HTTPS listener on
8443 and the existing service token. No stdio binary is started.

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
- The endpoint is protected by a Bearer service token; use HTTPS and keep the
  token off untrusted devices. Do not expose it without a token.
