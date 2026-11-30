# Epic M0 — Foundation

**Goal:** a local vault that can be created, captured into and inspected, with every change committed to Git.
**Platforms:** macOS and Linux.
**Out of scope:** encryption, remotes, indexing, MCP.

#### ✅ 0.1 — Cargo workspace and crate skeletons
* **Spec:** §2, §5
* **Deliverables:** workspace `Cargo.toml` and committed `Cargo.lock`; empty crates `fjord-core`, `fjord-git`, `fjord-index`, `fjord-mcp`, `fjord-curator`, `fjord-backup`, `fjord-cli`, `fjord-wasm`.
* **Done when:** `cargo build --workspace` and `cargo check --target wasm32-unknown-unknown -p fjord-core` pass.

#### ✅ 0.2 — `fjord.json` model, parser and schema
* **Spec:** §6.2, §6.3
* **Deliverables:** typed model and validation in `fjord-core`; `schemas/fjord-v1.json`.
* **Done when:** valid and invalid fixtures are accepted and rejected; zone folder names default to `raw`, `wiki`, `out`.

#### ✅ 0.3 — `fjord init` with configurable zone folders
* **Spec:** §6.1, §6.2; [`CLI.md`](../CLI.md) §3
* **Deliverables:** `fjord init [path] [--raw-dir] [--out-dir]` (interactive, with flags for every answer) creating the layout, `fjord.json`, `.gitignore`, `.fjordignore`, a `device_id`, and the first commit.
* **Done when:** `fjord init --raw-dir stdin --out-dir stdout` produces a vault using those folders.

#### ✅ 0.4 — Note format
* **Spec:** §6.4, §6.5
* **Deliverables:** wiki frontmatter parse/serialise and raw `.meta.json` sidecar in `fjord-core`, with ULID ids.
* **Done when:** round-trip tests pass natively and on `wasm32`.

#### ✅ 0.5 — `fjord capture`
* **Spec:** §6.4, §2 invariant 5
* **Deliverables:** `fjord capture <file|->` writing `<raw>/<client>/<timestamp>-<device_id>[-<slug>].<ext>` plus sidecar; `raw.max_file_mb` enforcement; `.fjordignore` respected.
* **Done when:** concurrent captures never collide and raw files are never overwritten.

#### ✅ 0.6 — Local Git commits and single-writer lock
* **Spec:** §2 invariant 2, §10.2
* **Deliverables:** commit-per-operation in `fjord-git`; `.fjord/lock` handling.
* **Done when:** a second writer waits or fails cleanly while the lock is held.

#### ✅ 0.7 — `fjord status` and `fjord log`
* **Spec:** §10.3; [`CLI.md`](../CLI.md) §3
* **Deliverables:** counts per zone, uncommitted and unpushed changes; history listing; `--json` output; global options and exit codes from CLI.md §1.
* **Done when:** output matches a fixture vault in both text and JSON form.

#### ✅ 0.8 — `fjord config get|set`
* **Spec:** §6.3; [`CLI.md`](../CLI.md) §3
* **Deliverables:** dot-path get/set on `fjord.json` with schema validation and a commit per change.
* **Done when:** invalid values are rejected with exit code 2 and the file is unchanged.

#### ✅ 0.9 — `fjord doctor` (baseline)
* **Spec:** [`CLI.md`](../CLI.md) §3
* **Deliverables:** checks for Git availability, vault layout, `fjord.json` validity and lock state, with plain-language fixes.
* **Done when:** each failing check in a broken fixture vault is reported with a fix.
