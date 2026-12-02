# Epic M1 — MCP MVP

**Goal:** a working MCP server over a local vault so Fjord can be test-run with real agents.
**Platforms:** macOS and Linux.
**Out of scope:** encryption, semantic search, OCR/Office extraction, OAuth and TLS for remote access (`--expose` only permits plain HTTP).

#### ✅ 1.1 — Incremental index keyed by blob OID
* **Spec:** §9.1
* **Deliverables:** `fjord-index` SQLite store (plain until M2) keyed by `(logical_path, git_blob_oid)`.
* **Done when:** modifying one file re-indexes only that file.

#### ✅ 1.2 — FTS5 keyword search and basic text extraction
* **Spec:** §6.4, §9.3
* **Deliverables:** FTS5 tables; extraction of Markdown, plain text and JSON into `.fjord/cache/`.
* **Done when:** search returns ranked hits across all three zones.

#### ✅ 1.3 — MCP server over stdio
* **Spec:** §8.2, §13.3
* **Deliverables:** `fjord serve --stdio` on `rmcp`, `owner` preset, fixed error codes, pagination.
* **Done when:** MCP Inspector connects and lists tools.

#### ✅ 1.4 — MVP tools
* **Spec:** §13.1, §13.4
* **Deliverables:** `fjord_search`, `fjord_list`, `fjord_read`, `fjord_capture`, `fjord_wiki_write` (with `base_hash` conflict check), `fjord_status`.
* **Done when:** each tool has integration tests against a fixture vault.

#### ✅ 1.5 — Localhost HTTP endpoint
* **Spec:** §8.5, §13.4
* **Deliverables:** `fjord serve --http 127.0.0.1:<port>` with one static owner token (hashed at rest), `Origin` validation.
* **Done when:** requests without a valid token are rejected; binding to non-loopback requires an explicit flag.

#### ✅ 1.6 — End-to-end test with real clients
* **Spec:** §13.4
* **Deliverables:** documented setup for Claude Code (stdio) and Open WebUI (HTTP).
* **Done when:** both clients can search, read, capture and write a wiki page.

#### ✅ 1.7 — CLI `search`, `read` and `index rebuild`
* **Spec:** §9; [`CLI.md`](../CLI.md) §4
* **Deliverables:** CLI commands sharing the MCP tool code paths, with `--json` output.
* **Done when:** CLI and MCP return the same results for the same query.

#### ✅ 1.8 — `fjord service install|uninstall|status`
* **Spec:** §1.4; [`CLI.md`](../CLI.md) §5
* **Deliverables:** launchd user agent (macOS) and systemd user unit (Linux) running `fjord serve --http`.
* **Done when:** the server starts at login, survives a crash restart, and `uninstall` removes it cleanly on both platforms.
