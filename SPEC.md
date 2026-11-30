# FJORD — Masterplan & Technical Specification

> **Document Version:** 1.0.0  
> **Status:** Draft / Architectural Baseline  
> **Target Audience:** Human Engineers & Autonomous Coding Agents  

---

## 1. Executive Summary & System Invariants

**Fjord** is a local-first, Git-versioned, privacy-gated personal knowledge fabric written in Rust. It bridges raw intake (`stdin`), living synthesized knowledge (`wiki`), and generated artifacts (`stdout`) across local workstations, headless servers, cloud AI agents, and cross-platform client apps.

### Core System Invariants (MUST NOT VIOLATE)
1. **Single Source of Truth (`fjord-core`):** All schema parsing, ignore rules, conflict resolution, encryption/decryption, and PII detection logic MUST live in `fjord-core` and compile cleanly to both native targets (`x86_64`/`aarch64`) and WebAssembly (`wasm32-unknown-unknown`).
2. **Git as Canonical State & Audit Log:** Every state mutation (`stdin` intake, `wiki` synthesis, `stdout` generation) MUST result in an atomic Git commit (and optional push) with traceable provenance.
3. **Zero Plaintext Leakage on Encrypted Remotes:** When repository encryption is enabled, remote Git hosts (GitHub, GitLab, Forgejo, Bitbucket) MUST only ever receive ciphertext. Decryption occurs strictly in memory within trusted boundaries.
4. **Server-Enforced Trust Boundaries:** Trust policies (`high` vs. `low`) are bound to authenticated MCP endpoints/tokens—NEVER self-declared by an LLM prompt or unauthenticated client header.
5. **Deterministic Intake Isolation:** External apps and drop-ins write exclusively to `stdin/`. Only the digestion pipeline mutates `wiki/`, and only generation tasks mutate `stdout/`.

---

## 2. High-Level Architecture

```text
+-----------------------------------------------------------------------------------+
|                                  CLIENTS & AGENTS                                 |
|                                                                                   |
|  [Open WebUI / LAN Agent]      [Cloud AI: Claude/ChatGPT]     [Fjord App (WASM)]  |
|   (Trust: HIGH / Full)          (Trust: LOW / Redacted)       (Direct Core Sync)  |
+-------------|-------------------------------|-------------------------|-----------+
              | Streamable HTTP / stdio       | Streamable HTTP (TLS)   | wasm32-bindgen
              v                               v                         |
+-----------------------------------------------------------+           |
|                 FJORD MCP SERVER (`fjord-mcp`)            |           |
|  - Endpoint/Token Trust Policy Enforcer                   |           |
|  - In-Memory Decrypt / Encrypt & LRU Cache                |           |
|  - PII & Secret Redaction / Flagging Engine               |           |
|  - Incremental Vector + Graph Query Engine                |           |
+-----------------------------|-----------------------------+           |
                              |                                         |
                              v                                         v
+-----------------------------------------------------------------------------------+
|                        SHARED RUST CORE (`fjord-core`)                            |
|  - `fjord.json` Policy & `.fjordignore` Matcher                                   |
|  - `stdin` / `wiki` / `stdout` State Machine & Cursor Tracker                     |
|  - Conflict Resolution Engine & Cryptographic Envelope (`age` / ChaCha20-Poly1305)|
+-----------------------------------------|-----------------------------------------+
                                          |
                 +------------------------+------------------------+
                 v                                                 v
+---------------------------------+               +---------------------------------+
|   GIT STORAGE & SYNC ENGINE     |               |    BACKUP & SNAPSHOT ENGINE     |
|  - Local Working Tree           |               |  - Per-Provider E2EE Policy     |
|  - Remote: GitHub/Forgejo/GitLab|               |  - Proton Drive / Google / iCloud|
+---------------------------------+               +---------------------------------+
```

---

## 3. Workspace & Crate Topology

The repository is organized as a Cargo workspace to enforce strict separation between pure domain logic (WASM-compatible) and OS/network side effects:

```text
fjord/
├── Cargo.toml                  # Workspace definition
├── crates/
│   ├── fjord-core/             # Pure Rust (no_std/std, wasm32-safe): schemas, crypto, PII rules, AST/wikilinks, conflict logic
│   ├── fjord-git/              # Git operations (git2 / gix), clean/smudge or tree-level encryption, commit/push
│   ├── fjord-index/            # Local SQLite + sqlite-vec + entity/link graph store (never committed to Git)
│   ├── fjord-mcp/              # Official `rmcp` server (stdio + Streamable HTTP), trust middleware, tool handlers
│   ├── fjord-backup/           # Backup provider traits (Proton Drive CLI, Google Drive API, macOS iCloud, Local/S3)
│   ├── fjord-cli/              # `fjord` binary (clap): init, clone, serve, digest, backup, status, audit-pii
│   └── fjord-wasm/             # `wasm-bindgen` bindings exposing `fjord-core` to Web/Mobile/Desktop apps
├── docs/                       # Development workflow and CI policy
└── SPEC.md                     # This document
```

### Key Crate Dependencies
* **MCP Protocol:** `rmcp` (official Rust MCP SDK supporting `stdio` and Streamable HTTP)
* **Cryptography:** `age` (recipient/identity encryption), `chacha20poly1305`, `argon2`, `zeroize`
* **Vector & Local Index:** `rusqlite` + `sqlite-vec` (embedded vector + relational graph tables)
* **Git Engine:** `git2` or `gix` (pure-Rust Git implementation)
* **CLI & Async Runtime:** `clap`, `tokio`, `serde`, `serde_json`, `tracing`

---

## 4. Repository Layout & Configuration (`fjord.json`)

### 4.1 Directory Structure
When `fjord init` executes, it initializes the following layout:

```text
<repo-root>/
├── fjord.json                  # Unencrypted structural & policy manifest
├── .fjordignore                # Gitignore-style exclusion rules for ingestion/indexing
├── .gitignore                  # Excludes `.fjord/` local runtime state
├── .fjord/                     # LOCAL ONLY (gitignored): sqlite index, cursor state, temp keys
│   ├── index.db                # Vector embeddings, graph edges, content hashes, PII flags
│   └── state.json              # Last processed commit SHA & digestion watermarks
├── stdin/                      # Raw intake zone (notes, web clips, app dumps, audio transcripts)
│   └── <source>/               # Subdirectories by source (e.g., `stdin/app/`, `stdin/cli/`, `stdin/drop/`)
├── wiki/                       # Canonical synthesized knowledge base
│   ├── index.md                # Master Map of Content (MOC) maintained by curator agent
│   ├── concepts/
│   ├── entities/
│   └── journal/
└── stdout/                     # Generated deliverables (reports, drafts, exports requested by user)
```

### 4.2 `fjord.json` Specification
`fjord.json` remains **unencrypted** at the repository root so any Fjord CLI, MCP server, or WASM client can inspect repository conventions before unlocking content.

```json
{
  "$schema": "https://raw.githubusercontent.com/kasunben/fjord/refs/heads/main/schemas/fjord-v1.json",
  "version": "1.0",
  "repo_id": "550e8400-e29b-41d4-a716-446655440000",
  "paths": {
    "stdin": "stdin",
    "wiki": "wiki",
    "stdout": "stdout"
  },
  "encryption": {
    "enabled": true,
    "algorithm": "age-x25519",
    "obfuscate_filenames": false,
    "encrypted_paths": ["stdin/**", "wiki/**", "stdout/**"]
  },
  "ingestion": {
    "schedule_cron": "0 * * * *",
    "archive_processed": true,
    "archive_dir": "stdin/.processed",
    "conflict_strategy": "suffix-node-timestamp"
  },
  "privacy": {
    "pii_detection": true,
    "flag_categories": ["EMAIL", "PHONE", "SSN", "API_KEY", "CREDIT_CARD", "IBAN", "CUSTOM_SECRET"],
    "low_trust_action": "redact",
    "high_trust_action": "flag_only"
  },
  "git": {
    "auto_commit": true,
    "auto_push": true,
    "remote": "origin",
    "branch": "main"
  },
  "backups": [
    {
      "name": "proton-primary",
      "provider": "proton-drive",
      "remote_path": "/Backups/Fjord",
      "encrypt_archive": false,
      "schedule_cron": "0 */6 * * *"
    },
    {
      "name": "gdrive-secondary",
      "provider": "google-drive",
      "remote_path": "FjordBackups",
      "encrypt_archive": true,
      "schedule_cron": "0 2 * * *"
    }
  ]
}
```

### 4.3 `.fjordignore` Rules
Uses standard glob syntax (`ignore` crate). Files matching `.fjordignore` (e.g., `*.tmp`, `stdin/scratch/**`, `*.DS_Store`) remain untouched on disk and are excluded from:
1. `stdin` -> `wiki` digestion queues.
2. Vector and graph indexing.
3. Automatic encryption/push triggers (unless explicitly tracked by Git).

---

## 5. Encryption, Security & Trust Boundaries

### 5.1 Repository Encryption Model
* **At-Rest Remote Protection:** Before `git add` / `git commit` pushes changes to a remote, `fjord-git` encrypts file payloads matching `encryption.encrypted_paths` using `age` public keys (supporting multiple recipient keys—e.g., workstation key + VPS key + recovery key).
* **In-Memory Decryption:** The MCP server loads the private identity key into memory at startup (from OS Keychain, `pass`, or environment secret). Files are decrypted **strictly in memory** into `Zeroizing<String>` buffers. Plaintext is never written to `/tmp` or Git working tree when operating in encrypted-working-tree mode.
* **Filename Obfuscation (Optional):** If `obfuscate_filenames: true`, files are stored on disk as `<sha256-prefix>.age` with an encrypted manifest mapping paths to hashes, preventing metadata leaks via Git file paths.

### 5.2 PII & Sensitive Data Pipeline
Every document passes through `fjord-core::privacy::Scanner` during indexing and prior to MCP serialization:
1. **Deterministic Layer:** High-precision regex and entropy scanners detect API keys, private keys, JWTs, credit cards (Luhn-validated), SSNs, IBANs, emails, and phone numbers.
2. **Contextual / Tag Layer:** Any note containing YAML frontmatter `sensitivity: high` or `private: true` is automatically flagged as sensitive regardless of regex matches.
3. **Action by Trust Tier:**

| Trust Tier | Typical Deployment | `wiki` & `stdout` Access | `stdin` Access | PII / Sensitive Content |
| :--- | :--- | :--- | :--- | :--- |
| **`HIGH`** | Local LAN Open WebUI, Local Claude Code (`stdio`) | Full Read / Write | Full Read / Write | Returned unredacted with metadata warning flags |
| **`LOW`** | VPS MCP endpoint exposed to Cloud AI (ChatGPT, Claude Web, Gemini) | Read / Append `stdout` | Read-only (filtered) | **Hard-redacted** (`[REDACTED:EMAIL]`, `[REDACTED:SECRET]`) or blocked if `sensitivity: high` |

### 5.3 Authentication & Endpoint Isolation
* `stdio` transport defaults to `HIGH` trust (local OS user boundary).
* Streamable HTTP transport (`fjord serve --http`) requires Bearer token authentication (`Authorization: Bearer <token>`), where each token maps explicitly to a configured `TrustTier` (`high` or `low`) in the server config.

---

## 6. Indexing, Vector Search & Graph Query Engine

To avoid performance bottlenecks on large repositories, `.fjord/index.db` maintains an **incremental local index** keyed by `(file_path, plaintext_sha256)`:

1. **Incremental Sync:** On Git commit/pull, Fjord compares current file hashes against `index.db`. Only added or modified files are decrypted, scanned for PII, chunked, embedded, and parsed for links. Unchanged files incur **zero** CPU/decrypt overhead.
2. **Vector Store (`sqlite-vec`):** Stores chunk embeddings (generated via local ONNX/Candle model or configured embedding endpoint) for semantic similarity search.
3. **Graph Store (Relational Edge Table):** Extracts `[[wikilinks]]`, Markdown links, `#tags`, and YAML frontmatter relations into `nodes` and `edges` SQLite tables, supporting fast multi-hop neighborhood traversal and structured filtering without an external graph database.

---

## 7. MCP Server Interface Specification (`fjord-mcp`)

The MCP server exposes standardized tools via `rmcp` over `stdio` or Streamable HTTP:

### 7.1 Exposed MCP Tools

| Tool Name | Parameters | Description & Behavior |
| :--- | :--- | :--- |
| `fjord_search` | `query: String`, `scope: Option<Vec<Zone>>`, `hops: u8`, `limit: usize` | Hybrid semantic vector search + keyword match + `N`-hop `[[wikilink]]` graph expansion. Applies trust-tier redaction before returning snippets. |
| `fjord_graph_query` | `entity_or_path: String`, `relation: Option<String>`, `depth: u8`, `exclude_pii: bool` | Structured GraphQL-style traversal returning connected nodes, backlinks, tags, and PII flag summaries. |
| `fjord_read_note` | `path: String` | Decrypts and returns a single file from `stdin`, `wiki`, or `stdout`, enforcing `.fjordignore` and trust-tier redaction rules. |
| `fjord_ingest_stdin` | `filename: String`, `content: String`, `source: String`, `tags: Vec<String>` | Writes new raw material into `stdin/<source>/`, scans for PII, updates index, and commits/pushes to Git. |
| `fjord_upsert_wiki` | `path: String`, `content: String`, `commit_message: String` | Creates or updates a synthesized page in `wiki/`, updates `wiki/index.md` links, re-indexes graph/vectors, and commits/pushes. |
| `fjord_write_stdout` | `filename: String`, `content: String`, `source_refs: Vec<String>` | Generates a requested deliverable inside `stdout/` with frontmatter provenance links, commits, and pushes. |
| `fjord_digest_pending` | `dry_run: bool` | Identifies all `stdin` files added/modified since `state.json` cursor and returns batches for the agent to synthesize into `wiki/`. |
| `fjord_status` | *(none)* | Returns repo sync status, pending `stdin` count, PII flag summary, active trust tier, and last backup timestamp. |

---

## 8. Multi-Source Conflict Resolution & Digestion Loop

### 8.1 Conflict Resolution Strategy
When multiple sources (e.g., Fjord Mobile WASM app + Open WebUI + CLI) push concurrently:
1. **Intake Isolation (`stdin`):** All clients write new files using collision-free naming: `stdin/<source>/<YYYYMMDD-HHMMSS>-<node-id>-<slug>.md`. Concurrent additions never collide.
2. **Pull-Before-Write & Deterministic Branching:** Before committing `wiki/` updates, Fjord performs `git pull --rebase`. If a true merge conflict occurs on a `wiki/` file, Fjord preserves both versions by writing `<path>.conflict-<node-id>-<timestamp>.md`, flags the conflict in `fjord_status`, and surfaces it to the next curator run for automated reconciliation.

### 8.2 Scheduled Digestion Loop (`fjord digest`)
Can be triggered either by an AI agent calling `fjord_digest_pending` or via background cron/systemd timer:
1. Read `last_digested_commit` from `.fjord/state.json`.
2. Diff `stdin/` between `last_digested_commit` and `HEAD` (filtering out `.fjordignore`).
3. Decrypt new/updated `stdin` entries in memory and scan for PII flags.
4. Feed batch + current `wiki/index.md` to the configured LLM curator preset.
5. Apply `wiki/` page creations/updates, update backlinks, advance `last_digested_commit`, and execute `git commit && git push`.

---

## 9. Backup Subsystem Specification (`fjord-backup`)

### 9.1 Per-Target Encryption Policy
Each backup target explicitly defines `encrypt_archive: bool`:
* **Non-E2EE Cloud Storage (Google Drive, S3, Dropbox):** `encrypt_archive` defaults to `true`. Fjord creates a deterministic tarball of the repository (or Git bundle) and encrypts it via `age` before upload.
* **E2EE Cloud Storage (Proton Drive, iCloud with Advanced Data Protection):** `encrypt_archive` defaults to `false` (relying on provider E2EE), while allowing the user to opt into `true` for double-layer zero-trust encryption.

### 9.2 Provider Implementations
1. **Proton Drive (`proton-drive` CLI):**
   * Invokes official `proton-drive filesystem upload --json` against the configured remote folder.
   * On headless Linux/VPS, relies on `pass` / `libsecret` credential store and batches uploads on scheduled intervals to stay well within Proton fair-use rate limits.
2. **Google Drive (Native Rust OAuth2 + REST API):**
   * Uses `reqwest` + OAuth2 refresh token flow to upload encrypted snapshots to a dedicated app/backup folder with retention rotation.
3. **iCloud Drive (`#[cfg(target_os = "macos")]`):**
   * Writes coordinated snapshots directly to `~/Library/Mobile Documents/com~apple~CloudDocs/FjordBackups` via `NSFileCoordinator`, allowing macOS `bird` daemon to sync with Apple E2EE. (On Linux/VPS, CLI gracefully reports iCloud as macOS/iOS-only.)

---

## 10. CLI Command Surface (`fjord`)

```bash
# Repository Lifecycle
fjord init [path] [--encrypt] [--remote <git-url>]   # Scaffold dirs, fjord.json, git, optional age keys
fjord clone <git-url> [path] [--key-file <path>]     # Pull existing repo, verify fjord.json, build local index

# MCP Server & Digestion
fjord serve [--stdio | --http 127.0.0.1:8742]        # Start MCP server (trust tier bound to token/transport)
fjord digest [--watch | --once]                      # Run stdin -> wiki digestion pipeline

# Backup Management
fjord backup add <proton-drive|google-drive|icloud> [--encrypt | --no-encrypt] [--schedule <cron>]
fjord backup run [--target <name>]                   # Trigger immediate on-demand backup
fjord backup list                                    # Inspect configured targets and last run status

# Diagnostics & Privacy Audit
fjord status                                         # Show git sync, index health, pending stdin, PII count
fjord audit-pii [--zone stdin|wiki|stdout]           # Scan repository and report flagged PII/secrets
```

---

## 11. Phased Implementation Roadmap

### Phase 1: Foundation (`fjord-core` + `fjord-git` + `fjord-cli`)
* [ ] Set up Cargo workspace and `fjord.json` / `.fjordignore` parser in `fjord-core`.
* [ ] Implement `age` encryption/decryption envelope and `Zeroizing` memory wrappers.
* [ ] Build `fjord init`, `fjord clone`, and `fjord status` with atomic Git commit/push and conflict-safe `stdin` naming.
* [ ] Verify `cargo build --target wasm32-unknown-unknown -p fjord-core` passes in CI.

### Phase 2: Privacy Scanner & Incremental Index (`fjord-index`)
* [ ] Implement deterministic PII/secret scanner (`fjord-core::privacy`) with redact vs. flag policies.
* [ ] Build SQLite + `sqlite-vec` incremental indexer keyed by `(path, sha256)`.
* [ ] Add Markdown `[[wikilink]]` and frontmatter parser to populate graph `nodes` and `edges` tables.

### Phase 3: MCP Server & Trust Boundaries (`fjord-mcp`)
* [ ] Implement `rmcp` server supporting both `stdio` and Streamable HTTP transports.
* [ ] Bind Bearer tokens to `HIGH` and `LOW` trust profiles and enforce pre-response redaction.
* [ ] Implement all 8 MCP tools (`fjord_search`, `fjord_graph_query`, `fjord_read_note`, `fjord_ingest_stdin`, `fjord_upsert_wiki`, `fjord_write_stdout`, `fjord_digest_pending`, `fjord_status`).
* [ ] Test end-to-end with Open WebUI (LAN high-trust) and MCP Inspector / Cloud client (low-trust).

### Phase 4: Backups & WASM Client Bridge (`fjord-backup` + `fjord-wasm`)
* [ ] Implement `BackupProvider` trait with `proton-drive` CLI adapter, Google Drive API adapter, and macOS iCloud adapter.
* [ ] Add cron/systemd scheduler helpers for `fjord backup` and `fjord digest`.
* [ ] Publish `fjord-wasm` npm/WASM package for the Fjord web/mobile/desktop note-taking app.

---

## 12. Verification & Acceptance Criteria

Before any release is marked complete, automated integration tests MUST verify:
1. **Zero-Leakage Remote Test:** Push encrypted notes to a bare local Git remote; assert `git show` on the remote contains zero plaintext tokens from the source note.
2. **Low-Trust Redaction Test:** Query an entry containing a mock SSN and API key via a `LOW`-trust MCP token; assert the response masks both values while a `HIGH`-trust token receives the original text with flag metadata.
3. **Incremental Index Performance Test:** Index 5,000 Markdown notes, modify 1 note, and assert re-indexing completes in `< 100ms` without re-embedding unchanged files.
4. **WASM Parity Test:** Run identical `fjord.json` validation, wikilink extraction, and PII scan test vectors in native Rust and `wasm32` and assert byte-identical JSON outputs.