# AGENTS.md — Autonomous Coding Agent Instructions for Fjord

This document defines mandatory architectural rules, crate boundaries, token-efficiency guardrails, Git/PR workflows, and verification gates for AI agents (**Claude Code, Codex, Antigravity, OpenCode, and Open WebUI**) working on **Fjord**.

* **Active Task Context:** Read `CURRENT_TASK.md` first if it exists. If it does not exist, ask the developer which task or workstream leg to start (or run `/fj-task-start`).
* **Full Architecture & Schemas:** See `docs/SPEC.md`.
* **Workflow & Branching:** See `docs/development-workflow.md` and `CONTRIBUTING.md`.

---

## 1. Non-Negotiable Architectural Invariants

Every pull request, refactor, or feature implementation MUST obey these six invariants:

1. **WASM Purity in `fjord-core`:**
   * `crates/fjord-core` MUST remain 100% compatible with `wasm32-unknown-unknown`.
   * **FORBIDDEN in `fjord-core`:** `std::fs`, `std::process`, `tokio`, OS keychain bindings, raw sockets, or native C-bindings (`rusqlite`, `git2`).
   * All I/O, Git, SQLite, network, and OS interactions belong in `fjord-git`, `fjord-index`, `fjord-mcp`, `fjord-backup`, or `fjord-cli`.
2. **Zero Plaintext on Encrypted Remotes:**
   * When `encryption.enabled == true` in `fjord.json`, plaintext note content MUST NEVER be committed to Git or written to unencrypted temporary files (`/tmp`).
   * Decrypted strings and key material MUST be wrapped in `zeroize::Zeroizing<T>` and decrypted strictly in memory.
3. **Server-Enforced Trust Boundaries (`fjord-mcp`):**
   * Trust tiers (`TrustTier::High` vs. `TrustTier::Low`) MUST be resolved from authenticated transport/token configuration in `fjord-mcp`.
   * NEVER allow an MCP tool argument, LLM prompt, or client-supplied header to escalate its own trust level.
   * All PII/secret redaction MUST execute inside `fjord-mcp` *before* serializing tool responses.
4. **Strict Zone Separation (`stdin` / `wiki` / `stdout`):**
   * External ingestion tools write ONLY to `stdin/<source>/`.
   * Digestion/curation tools write ONLY to `wiki/`.
   * Deliverable generation tools write ONLY to `stdout/`.
   * `fjord.json` at the repository root MUST remain unencrypted.
5. **Incremental Indexing Only:**
   * `fjord-index` MUST key operations on `(file_path, plaintext_sha256)`. Never re-embed or re-parse unchanged files during sync or query cycles.
6. **Mirrored Multi-Tool Skills Parity:**
   * `.agents/skills/` and `.claude/skills/` MUST stay byte-identical at all times. Any edit to a skill file MUST be mirrored to its counterpart immediately and verified with `./scripts/check-skills-sync.sh`.

---

## 2. Token-Efficiency & Context Budget Rules

Minimize token usage across every agent session:

1. **Bounded Reads:** Read `AGENTS.md` and `CURRENT_TASK.md` (plus cited sections of `docs/SPEC.md` and the 2–5 files directly touched by the task). Do NOT scan unrelated crates or dump full large files.
2. **No Duplicate Reads:** Never re-read a file already loaded in the current session unless modified externally. Use targeted line ranges or `rg` symbol searches.
3. **Compact Plan First:** Before editing code, output a concise 3–5 bullet plan naming the exact target files.
4. **Tiered Verification:**
   * *Inner loop:* Run targeted crate checks (`cargo check -p <crate>`, `cargo test -p <crate> <test_name>`).
   * *Closeout:* Run `/fj-verify` and return only a compact **pass/fail summary table**—never paste raw multi-hundred-line compiler or test logs unless diagnosing a specific failure.

---

## 3. Cargo Workspace & Crate Responsibilities

| Crate | Allowed Dependencies & Responsibility | Forbidden |
| :--- | :--- | :--- |
| `fjord-core` | Pure domain models, `fjord.json` & `.fjordignore` logic, `age`/AEAD crypto primitives, PII/secret scanner, Markdown `[[wikilink]]` parser, conflict naming. | Filesystem I/O, network calls, async runtimes, native C libs. |
| `fjord-git` | Git repo initialization, diffing, rebase-before-push, conflict copy fallback (`*.conflict-*`), encrypted tree/blob hooks. | MCP protocol types, SQLite queries, backup provider SDKs. |
| `fjord-index` | `.fjord/index.db` (`rusqlite` + `sqlite-vec`), incremental chunk embedding, relational graph edge queries (`nodes`, `edges`). | Direct Git remote pushes, MCP HTTP server setup. |
| `fjord-mcp` | `rmcp` server (`stdio` + Streamable HTTP), Bearer token auth middleware, trust-tier redaction wrapper, the 8 MCP tools. | Raw `git` CLI shelling when `fjord-git` APIs exist. |
| `fjord-backup` | `BackupProvider` trait, archive/bundle builder, `proton-drive` CLI adapter, Google Drive REST client, `#[cfg(target_os = "macos")]` iCloud adapter. | Mutating `wiki/` or `stdin/` state. |
| `fjord-cli` | `clap` CLI entrypoint (`init`, `clone`, `serve`, `digest`, `backup`, `status`, `audit-pii`), tracing setup, config loading. | Business logic that belongs in `fjord-core`. |
| `fjord-wasm` | Thin `wasm-bindgen` wrappers exposing `fjord-core` types/functions to JS/TS clients. | Duplicate domain logic not present in `fjord-core`. |

---

## 4. Coding Standards & Privacy Hygiene

* **Error Handling:** Use `thiserror` in library crates (`fjord-core`, `fjord-git`, `fjord-index`, `fjord-mcp`, `fjord-backup`). Use `anyhow` ONLY in `fjord-cli` and tests. Never use `.unwrap()` or `.expect()` in non-test library code.
* **Async & Concurrency:** Never block the `tokio` runtime in `fjord-mcp` or `fjord-backup`. Wrap CPU-heavy encryption, embedding, or SQLite calls in `tokio::task::spawn_blocking`.
* **Privacy & Logging (`tracing`):** **NEVER** log decrypted note contents, user queries containing potential PII, Bearer tokens, or private keys at any log level. Log only file paths, content hashes, byte sizes, and redacted category counts.
* **Collision-Safe File Naming:** Generated `stdin` files MUST follow `stdin/<source>/<YYYYMMDD-HHMMSS>-<node-id>-<slug>.md`.

---

## 5. Git, Branching & PR Conventions

* **Branches:** Branch from an up-to-date `develop` (`feat/<slug>`, `fix/<slug>`, `docs/<slug>`, `chore/<slug>`). Never force-push `develop` or `main`.
* **Commits:** Use `type(scope): summary` (`<= 72` chars, imperative mood). Explain *why* and what was verified in the body. Include an appropriate AI co-author trailer when assisting (e.g., `Co-Authored-By: Claude Code <noreply@anthropic.com>` or `Co-Authored-By: OpenAI Codex <noreply@openai.com>`).
* **Pull Requests:** One logical change or workstream leg per PR, opened as a **draft** (`gh pr create --draft`) targeting `develop` (merged via **rebase and merge**). Update `docs/SPEC.md`, `docs/ROADMAP.md`, and matching `docs/epics/<file>.md` status (`✅`) in the same PR, and delete `CURRENT_TASK.md` before final commit.

---

## 6. Mandatory Verification Gates

Before closing any task or opening a PR, all checks must pass with zero warnings:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --target wasm32-unknown-unknown -p fjord-core
./scripts/check-skills-sync.sh
```

### Feature-Specific Test Requirements
* **`fjord-core::crypto` or `fjord-git`:** Assert a bare Git remote receives zero plaintext substrings when `encryption.enabled = true`.
* **`fjord-core::privacy` or `fjord-mcp`:** Assert `TrustTier::High` returns unredacted text + flags, while `TrustTier::Low` hard-redacts PII/secrets.
* **`fjord-index`:** Assert unchanged `(path, sha256)` entries are skipped on re-index.