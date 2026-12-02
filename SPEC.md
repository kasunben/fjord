# FJORD — Technical Specification

> **Spec Version:** 0.1.7
> **Status:** Draft. Becomes `1.0.0` once the baseline is agreed.
> **Target Audience:** Human engineers and autonomous coding agents
> **Delivery Plan:** [`docs/ROADMAP.md`](docs/ROADMAP.md) and [`docs/epics/`](docs/epics/)
> **CLI Reference:** [`docs/CLI.md`](docs/CLI.md)

---

## 1. Overview

### 1.1 What Fjord Is
**Fjord** is a local-first, Git-versioned, privacy-gated personal knowledge system written in Rust, inspired by the "LLM Wiki" model:

* **Raw** sources go in: Markdown, PDF, images, screenshots, Word, Excel, JSON, web clips, app captures.
* An **AI curator** (local or cloud model) reads raw sources and maintains a **wiki** of Markdown pages.
* **Out** holds deliverables produced on request (reports, drafts, exports) in any format.
* Everything lives in a Git repository (the **vault**). It can be encrypted so Git hosts and backup providers only ever see ciphertext.
* Your devices, client apps and AI agents reach the vault through Fjord: the CLI, an MCP server, or the WASM core embedded in apps. Each one sees only what its access level allows.
* Key handling is invisible to the user. They save one recovery kit, approve new devices and apps, and recover with the kit if every device is lost.

### 1.2 Glossary
| Term | Meaning |
| :--- | :--- |
| **Fjord** | The software: crates, CLI, MCP server, WASM core. |
| **Vault** | One Git repository managed by Fjord. |
| **Zone** | A logical area of the vault: `raw`, `wiki` or `out`. Each maps to a folder (§6.2). |
| **Curator** | The AI process that turns raw sources into wiki pages (§11). |
| **Client** | Anything that talks to a vault: a device, an app, an AI agent. |
| **Device** | A client that holds its own key and can decrypt (§7.4). |
| **Preset / Scope** | The access level granted to a client (§8.2). |
| **Sensitivity** | A note's level: `public`, `internal`, `private`, `secret` (§8.1). |
| **Data key** | The per-sensitivity key that encrypts vault content (§7.3). |
| **Recovery kit** | The 24-word phrase and printable PDF created at `fjord init` (§7.6). |

### 1.3 Non-Goals
* Not a team or multi-tenant product. One owner per vault.
* Not real-time collaborative editing.
* Not a general-purpose file sync service.
* No server-side key escrow. Losing every device **and** the recovery kit means the data cannot be recovered.

### 1.4 Platforms (v1)
* **Supported:** macOS and Linux, for the CLI, the MCP server (stdio and HTTP) and backups.
* **Later:** Windows; mobile and web through the WASM core (M7).

---

## 2. System Invariants (MUST NOT VIOLATE)

1. **Single Source of Truth (`fjord-core`):** Schema parsing, ignore rules, encryption, merge logic, access policy and privacy detection live in `fjord-core`. It compiles for native targets and `wasm32-unknown-unknown`, with no filesystem, network, thread or process access.
2. **Git Is the Canonical State:** Every mutation (capture, wiki write, out write, key change) produces a Git commit with provenance.
3. **Zero Plaintext Leaves Trusted Devices:** With encryption on, Git objects, remotes, backups, logs and temp files contain only ciphertext. Plaintext exists only in memory and in the owner's local working tree (§7.1).
4. **Server-Enforced Access:** A client's preset and scope come only from its authenticated transport or token, never from tool arguments, prompts or unauthenticated headers. Default deny.
5. **Raw Is Write-Once and Data-Only:** Raw files are never edited after capture. Raw content is treated as data and can never trigger actions (§8.4).
6. **Zone Write Rules:** Clients with the `capture` preset write only to `<raw>/<client>/`. The wiki is written by the curator and the owner. Out is written by clients whose scope grants it.

---

## 3. Threat Model

**Protected assets:** note contents; file names and structure; keys; access tokens; the local index.

| Actor | Assumption | Mitigation |
| :--- | :--- | :--- |
| Git host, backup provider | Curious or breached | Only ciphertext leaves devices; residual metadata leaks are listed in §7.7 |
| Network attacker | Can observe traffic | TLS on every remote connection |
| Cloud AI or remote agent | Logs everything it receives | Receives only what its scope allows, redacted (§8) |
| Raw content | May contain hidden instructions (web clips, PDFs) | Data-only handling and hard tool limits (§8.4) |
| Leaked token | Anyone may use it | Narrow scope, expiry, revocation, audit log (§8.5) |
| Compromised Fjord server | Has the keys it holds | Servers hold only the levels they need (§8.5) |
| Attacker with write access to the Git repo | Can plant files or key requests | Signed device list and code-matched pairing (§7.5) |
| Lost or stolen device | Attacker has the disk | Full-disk encryption, keychain-held keys, encrypted index (§9.2), remote device removal |

**Out of scope:** malware running as the user on an unlocked machine; an AI the owner deliberately grants full access; nation-state attackers.

**Security goals:**
1. Hosts never see note contents.
2. Each client sees only what its scope allows.
3. Access level comes from authentication only.
4. Every agent read is logged locally.
5. Raw content can never trigger actions.
6. Losing a device never means losing data.

---

## 4. High-Level Architecture

```text
+------------------------------------------------------------------------------------+
|                                 CLIENTS & AGENTS                                   |
|  [Owner devices: CLI, apps]   [Capture apps]     [Cloud AI / Open WebUI / readers] |
|   hold device keys             hold public keys   hold tokens, no keys             |
+--------|-------------------------|-----------------------|-------------------------+
         | stdio / local           | Git host API or        | Streamable HTTP (TLS,
         |                         | Fjord HTTP             | OAuth 2.1 or static token)
         v                         v                       v
+------------------------------------------------------------------------------------+
|                         FJORD MCP SERVER (`fjord-mcp`)                             |
|  scope enforcement · redaction · audit log · rate limits · curator runner          |
+-----------------------------------------|------------------------------------------+
                                          v
+------------------------------------------------------------------------------------+
|                       SHARED RUST CORE (`fjord-core`, WASM-safe)                   |
|  fjord.json & .fjordignore · zones · note format · AES-SIV / age envelopes ·       |
|  key wrapping & signed device list · merge logic · access policy · detectors       |
+--------------------|------------------------------|--------------------------------+
                     v                              v
+-------------------------------+    +-----------------------+    +-------------------+
| GIT (`fjord-git`)             |    | INDEX (`fjord-index`) |    | BACKUP            |
| filters, merge driver, sync   |    | SQLCipher, FTS5, vec  |    | folder / rclone   |
+-------------------------------+    +-----------------------+    +-------------------+
```

---

## 5. Workspace & Crate Topology

```text
fjord/
├── Cargo.toml                  # Workspace definition
├── crates/
│   ├── fjord-core/             # Pure Rust, wasm32-safe: schemas, crypto envelopes, keys, policy, merge, detectors
│   ├── fjord-git/              # Git operations, clean/smudge/textconv filters, merge driver, sync
│   ├── fjord-index/            # Local SQLCipher index: FTS5, sqlite-vec, link graph, extraction cache
│   ├── fjord-mcp/              # `rmcp` server (stdio + Streamable HTTP), auth, scopes, audit, tool handlers
│   ├── fjord-curator/          # Model adapters (OpenAI-compatible, Anthropic) and the digest loop
│   ├── fjord-backup/           # Backup providers (`folder`, `rclone`), restore and verify
│   ├── fjord-cli/              # `fjord` binary (clap)
│   └── fjord-wasm/             # `wasm-bindgen` bindings exposing `fjord-core` to apps
├── schemas/                    # JSON Schemas (`fjord-v1.json`)
├── docs/                       # Roadmap, epics, development workflow, CI policy
└── SPEC.md                     # This document
```

### Key Dependencies
* **MCP:** `rmcp` (stdio and Streamable HTTP)
* **Crypto:** `age` (X25519 recipients, raw files, key wrapping), `aes-siv` (deterministic wiki/out encryption), `ed25519-dalek` (device-list signatures), `hkdf` + `sha2`, `bip39`, `zeroize`
* **Index:** `rusqlite` with SQLCipher, FTS5, `sqlite-vec`
* **Git:** `git2` or `gix`
* **Runtime:** `clap`, `tokio`, `serde`, `serde_json`, `tracing`

---

## 6. Vault Layout & Configuration

### 6.1 Directory Structure
```text
<vault-root>/
├── fjord.json                  # Plaintext manifest (§6.3)
├── .fjordignore                # Exclusions from capture, indexing and curation
├── .gitattributes              # Fjord filter, diff and merge driver bindings (§7.2)
├── .gitignore                  # Excludes `.fjord/`
├── keys/                       # Committed: public keys, wrapped data keys, signed device list (§7.4)
│   ├── devices.json            # Signed device list
│   ├── recipients/             # Per-level public keys for raw capture
│   ├── wrapped/<device_id>/    # Data keys wrapped to each device and the recovery key
│   └── requests/               # Pending pairing requests
├── .fjord/                     # LOCAL ONLY (gitignored)
│   ├── index.db                # SQLCipher index (§9)
│   ├── cache/                  # Extracted text from raw files (rebuildable)
│   ├── audit.log               # Append-only access log (§8.5)
│   ├── tokens.json             # Hashes of static tokens, never the tokens (§8.5)
│   └── lock                    # Single-writer lock (§10.2)
├── raw/                        # Raw zone (folder name configurable)
│   └── <client>/               # One folder per client, e.g. `raw/cli/`, `raw/phone/`
├── wiki/                       # Wiki zone: Markdown only
│   ├── index.md                # Generated (§6.6)
│   ├── concepts/
│   ├── entities/
│   └── journal/
└── out/                        # Out zone (folder name configurable): any format
```

### 6.2 Zones and Folder Names
Zones are logical names used everywhere in Fjord: in MCP parameters, presets, encryption rules and `.fjordignore`. Folder names come from `fjord.json` `paths`:

* **Defaults:** `raw`, `wiki`, `out`.
* **Custom names** are chosen at init, e.g. `fjord init --raw-dir stdin --out-dir stdout`.
* **Renaming after init** is out of scope for v1 (it requires a move commit and ledger rewrite).

This spec writes `<raw>`, `<wiki>` and `<out>` when it means the configured folder.

### 6.3 `fjord.json`
`fjord.json` stays plaintext so any client can read the vault's conventions before unlocking it. The schema lives in `schemas/fjord-v1.json` (roadmap task 0.2).

```json
{
  "$schema": "https://raw.githubusercontent.com/kasunben/fjord/v0.1.0/schemas/fjord-v1.json",
  "version": 1,
  "vault_id": "01JDX5W6Q8T2Z3N4M5P6R7S8T9",
  "paths": { "raw": "raw", "wiki": "wiki", "out": "out" },
  "devices": [
    { "device_id": "k7f3", "name": "MacBook Pro", "preset": "owner" }
  ],
  "encryption": {
    "enabled": true,
    "hashed_wiki_paths": false,
    "capture_default_sensitivity": "private"
  },
  "raw": { "max_file_mb": 25 },
  "curator": {
    "device_id": "k7f3",
    "providers": [
      { "name": "local", "kind": "openai-compatible", "base_url": "http://127.0.0.1:11434/v1", "model": "llama3.1", "max_sensitivity": "secret" },
      { "name": "claude", "kind": "anthropic", "model": "claude-sonnet-5-5", "max_sensitivity": "internal", "enabled": false }
    ],
    "auto_merge_sources": ["cli"],
    "max_changes_per_run": 25
  },
  "embedding": { "kind": "local", "model": "bge-small-en-v1.5" },
  "privacy": { "detectors": true, "ner": true },
  "git": { "remote": "origin", "branch": "main", "push_idle_seconds": 60 },
  "backups": [
    { "name": "icloud", "provider": "folder", "path": "~/Library/Mobile Documents/com~apple~CloudDocs/FjordBackups", "encrypt_archive": true, "schedule_cron": "0 */6 * * *" },
    { "name": "gdrive", "provider": "rclone", "remote": "gdrive:FjordBackups", "encrypt_archive": true, "schedule_cron": "0 2 * * *" }
  ]
}
```

Secrets (tokens, API keys, the user word list) never go in `fjord.json`. They live in the OS keychain or in `.fjord/`.

### 6.4 Raw File Handling
* **Any file type** may be captured.
* **Text extraction:** PDF text, OCR for images, Word/Excel parsing. Extracted text goes to `.fjord/cache/` and is never committed. Indexing, privacy detection and the curator all work on the extracted text; the original is unchanged.
* **Write-once:** a raw file is never modified after capture. Corrections are new captures.
* **Size limit:** `raw.max_file_mb` (default 25). Git LFS may be considered later.
* **File naming:** `<raw>/<client>/<YYYYMMDDTHHMMSSZ>-<device_id>[-<slug>][-<n>].<ext>`. The slug is omitted when encryption is on (§7.7). Names are claimed with exclusive create, so nothing is ever overwritten; when a name is taken, a counter `-<n>` (from 2) is added.
* **Captured over MCP:** the content travels in the call (text or base64), never as a path on the server, and is stored in `<raw>/mcp/`. The server chooses the folder; a tool argument cannot. A capture is refused if its folder is reached through a symlink.
* **Sidecar:** each raw file has `<name>.meta.json` holding `id` (ULID), `client`, `device_id`, `captured_at` (RFC 3339), `original_name` (encrypted), `sensitivity`, `tags`. Sidecars are strict JSON: unknown fields are rejected, and only `original_name`, `sensitivity` and `tags` are optional (absent sensitivity means `private`).
* **Unreadable sidecar:** a raw file counts as `secret` when something is at its sidecar's path that cannot be read as a sidecar: invalid by the rules above (an unknown field or level included, so also one written by a newer version with new fields), not UTF-8, a symlink or folder, or unreadable on disk. Nothing is taken from such a sidecar: no id, capture details or tags. A raw file with **no** sidecar is simply unlabelled (`private`), so files added by hand stay searchable. A sidecar that Git ignores is still read.

### 6.5 Wiki Note Format
Wiki pages are Markdown with YAML frontmatter:

```yaml
---
id: 01JDX6A1B2C3D4E5F6G7H8J9K0   # ULID, stable across renames
title: Example Concept
type: concept                     # concept | entity | journal | ...
sensitivity: private              # public | internal | private | secret
tags: [example]
sources: [01JDX5Z...]             # raw ids this page was built from
created: 2026-11-30T19:00:00Z
updated: 2026-11-30T19:00:00Z
locked: false                     # true keeps the curator out
---
```

**Reading and writing frontmatter:**
* Every field is optional when reading, because people write pages too; the curator fills the gaps. A page without a leading `---` line has no frontmatter. A UTF-8 byte order mark before that line, and spaces after either `---` line, are ignored.
* **Unreadable frontmatter** gives no fields. The page counts as `secret` if any `sensitivity` line in the block says anything but plainly `public`, `internal` or `private`; otherwise as `private`, whatever it says. The key is matched in any letter case, indented or quoted, with or without its colon, and a block that never closes runs to the end of the page. A Markdown file in UTF-16 always counts as `secret`, because its label cannot be read.
* **Other spellings of the label:** in a readable block, a top-level key that matches `sensitivity` in the same loose way (e.g. `Sensitivity:`) is not read as the label, but it raises the page to `secret` unless it says plainly `public`, `internal` or `private`. `fjord_wiki_write` refuses such a block, stored or sent, so the line is never silently dropped.
* Fjord reads a YAML subset: plain, single- and double-quoted scalars, flow lists (`[a, b]`), block lists (`- a`), booleans, `~`/`null`, and ` # comments`. Fjord's keys must use that subset; a map or block text under one of them is an error that names the line.
* Keys Fjord does not know (e.g. `aliases`), comment lines and blank lines are kept verbatim and in order, after Fjord's keys.
* Fjord writes its keys in the order above, quotes values only when YAML would misread them (e.g. `"yes"`, `"42"`, `"a: b"`), writes lists as flow lists, and omits empty lists, absent fields and `locked: false`. Frontmatter lines are written with `\n`; the body is kept byte for byte.
* Tags are non-empty, contain no whitespace and do not start with `#`. Timestamps are RFC 3339; Fjord writes whole seconds in UTC.

### 6.6 Generated Index Pages
`<wiki>/index.md` and one `index.md` per wiki folder are **generated** from frontmatter, not written by the AI. The curator finds context through search.

### 6.7 `.fjordignore`
Glob syntax (`ignore` crate). Matching files are excluded from capture, indexing and curation.

---

## 7. Encryption & Keys

### 7.1 Mode: Plaintext Working Tree, Encrypted Git
* The owner's local working tree is plaintext, so normal editors work (Obsidian, VS Code). It relies on full-disk encryption.
* Git objects, the remote and backups contain only ciphertext. Encryption happens in Git clean/smudge filters.
* A device without the right key sees ciphertext in its working tree.
* An encrypted-remote mode (git-remote-gcrypt style, hiding names and messages) may be added later as a "maximum privacy" option.

### 7.2 Envelopes
| Zone | Algorithm | Why |
| :--- | :--- | :--- |
| `wiki`, `out` | **AES-SIV** (deterministic), associated data = level ‖ key epoch ‖ logical path | Same plaintext gives same ciphertext: no churn, stable blob IDs, merges possible |
| `raw` | **`age`** to the level's X25519 recipient | Capture clients need only public keys; raw is write-once so random ciphertext costs nothing |

* **Header:** every encrypted file starts with a plaintext header `FJORD1 <level> <epoch>` so readers know which data key to use.
* **Raw filter stability:** the clean filter returns the existing blob when the plaintext hash is unchanged, so re-checkouts never create new ciphertext.
* **Git integration** (`.gitattributes`): `filter=fjord` (clean/smudge), `diff=fjord` (`textconv` decrypts for local diffs), `merge=fjord` (merge driver: decrypt both sides, three-way merge, re-encrypt).
* **Accepted cost:** every edit stores a full new ciphertext blob, and the host's diff view is useless.

### 7.3 Data Keys
* Each sensitivity level has a **data key bundle**: an AES-SIV key for wiki/out and an `age` X25519 identity for raw.
* Bundles have an **epoch**, increased on rotation.
* Raw files are encrypted at capture time to `encryption.capture_default_sensitivity` (default `private`), unless the client chooses a level. If the curator later classifies a raw file higher, the sidecar records the new level and access control enforces it, but the file stays encrypted under its capture level (documented limit of write-once).

### 7.4 Devices
* Each device has an `age` X25519 key (decryption) and an Ed25519 key (signing), stored in the OS keychain (macOS Keychain / Secure Enclave where possible; Linux Secret Service, falling back to an encrypted file). Windows Credential Manager and browser storage (non-extractable WebCrypto key, optional passkey PRF unlock) come later.
* Data key bundles are **wrapped** to each device for the levels it may read and committed under `keys/wrapped/<device_id>/`.
* Content is encrypted once; every device reads the same files through its own wrapped copy. Adding a device never re-encrypts content.
* `keys/devices.json` lists devices and their levels and is **signed** by an existing owner device. Devices reject keys and wrapped bundles not covered by a valid signature.

### 7.5 Pairing (Adding a Device or App)
1. The new device creates its keys and commits a request to `keys/requests/` (or shows a QR code when both devices are nearby).
2. An existing owner device shows: "**Pixel 9** wants access. Code **482‑913**. What can it do?"
3. The user checks the code matches on both screens, picks an access level in plain language, and approves.
4. The approving device wraps the allowed bundles to the new device, updates and re-signs `devices.json`, and commits.

The matching code protects against an attacker who can write to the repository. If no other device is available, the recovery kit can approve instead.

### 7.6 Recovery Kit
* Created at `fjord init`: a **24-word BIP-39 phrase** plus a printable PDF with a QR code. The user confirms it ("type word 7").
* The recovery identity is derived deterministically: `HKDF-SHA256(phrase entropy, info = "fjord-recovery-v1")` → X25519 identity and Ed25519 signing key.
* Every data key bundle is also wrapped to the recovery identity, so it can read every level and sign the device list.
* Never stored in the vault, `.fjord/` or backups.
* **Optional second recovery method:** a second printed kit or a trusted person's device.

### 7.7 Removal and Rotation
* **Remove a device:** delete its wrapped bundles, re-sign `devices.json`, and rotate the epoch of every level it could read. One action for the user.
* **Rotation** applies to new writes. Re-encrypting current files is optional. Old history stays readable to anyone who held the old key (documented limit).

### 7.8 Residual Metadata Leaks
With encryption on, a host still sees: file paths, sizes and counts; commit times; identical files; each file's sensitivity level (header); the device list. Mitigations:
1. Generic commit messages (`fjord sync`); the real message is encrypted in the commit body and shown by `fjord log`.
2. No slugs in raw file names.
3. Batched pushes (§10.3).
4. Opt-in `encryption.hashed_wiki_paths` with an encrypted path map.

---

## 8. Access Control & Privacy

### 8.1 Sensitivity
* Levels, low to high: `public`, `internal`, `private`, `secret`. **Unlabelled means `private`.**
* The curator proposes a level; the owner can override it.

### 8.2 Presets and Scopes
A client's grant is a **preset**, optionally narrowed (paths, tags, zones), plus an expiry. Apps show presets under plain-language labels.

| Preset | Label shown to users | Permissions | Max sensitivity | Redaction |
| :--- | :--- | :--- | :--- | :--- |
| `owner` | Full access | Everything | `secret` | Flags only |
| `curator` | Curator | Read raw and wiki; write wiki via review branch | Per provider | Secrets removed |
| `capture` | Add notes only | Write `<raw>/<client>/` only | — | — |
| `assistant` | Everyday notes | Read wiki and out; write out | `internal` | On |
| `reader` | Read only | Read wiki, limited to paths or tags | `internal` | On |

Local stdio defaults to `owner`.

### 8.3 Redaction (Within Allowed Notes)
1. **Primary control** is the scope: notes above the client's level are invisible. Default deny.
2. **Safety net:**
   * Pattern detectors with checksums: emails, phone numbers, cards (Luhn), IBANs, API keys, private keys, JWTs, high-entropy secrets.
   * A small local entity-recognition model for names and places.
   * A user word list (family names, home address, employer), kept outside the vault.
3. **No leaks through search:** hidden notes never affect ranking, counts or errors. "Not allowed" returns "not found".

### 8.4 Prompt Injection
* **Hard limits enforced by tools, not prompts:** the curator writes only to the wiki, has no network access, and cannot change configuration or keys.
* **Review branch:** curator runs commit to `curator/<run>`; the owner merges. Sources listed in `curator.auto_merge_sources` may auto-merge; web clips always need review.
* **Labelled sources:** raw content is passed in marked blocks with a trust label.
* **Change limits:** a run cannot change or delete more than `curator.max_changes_per_run` pages.
* **Secrets removed** before content reaches any model.
* **Provenance:** every wiki page lists its `sources`.

### 8.5 Remote Endpoint
* Binds to `127.0.0.1` by default; exposing it needs an explicit flag. Use a TLS reverse proxy, or Tailscale/WireGuard for personal devices.
* **OAuth 2.1** (MCP authorization spec) for cloud connectors: Fjord acts as a minimal single-user authorization server with a consent screen to choose the preset.
* **Static tokens** for CLI, scripts and Open WebUI: 256-bit random, stored only as hashes, shown once, with name, scope, expiry and revocation.
* Per-token rate and request-size limits; `Origin` header validation.
* **Audit log** (`.fjord/audit.log`, append-only): time, token name, tool, returned paths, redaction counts. No content.
* A server holds only the data keys for the levels its clients may read.

**In the MVP** the HTTP endpoint is `/mcp` (Streamable HTTP, without sessions) and there is one token, `owner`: `fjord_` and 256 random bits, with only its SHA-256 in `.fjord/tokens.json` (mode 0600), read on every request so that removing it revokes the token at once. A new token is shown once and only on a terminal, so it never reaches a service's log. Every request with an `Origin` header is refused, and on a loopback address so is a `Host` that neither names that machine nor was added by the owner with `--allow-host` (for example `host.docker.internal`). `--expose` permits other addresses, without TLS or the `Host` check. A stopping server takes no new connections and answers the requests in progress first, allowing as long as a write can take. Named tokens, narrower scopes, expiry, rate limits and the audit log arrive with M5.

---

## 9. Index & Search (`fjord-index`)

### 9.1 Change Detection
* Keyed by `(logical_path, git_blob_oid)`. Fjord compares indexed blob OIDs with the current tree and decrypts only changed files. Stable thanks to deterministic encryption (§7.2).
* The plaintext SHA-256 is also stored for duplicate detection.
* Current OIDs come from Git itself: the index's OID for clean tracked files, and `git hash-object` (with Git's filters) for modified and untracked files, so uncommitted work is indexed too.
* Indexed files: everything in the three zones except dotfiles and dot-folders, raw sidecars (their metadata joins the raw file's entry), `.fjordignore` matches, and symlinks (including anything reached through one), so nothing outside the vault is ever read.
* Each entry also stores the note's id (sidecar, else frontmatter), tags, page type and date. A note's date is when a raw file was captured, or a page's `updated` (else `created`) time.
* The index is a cache in `.fjord/index.db`. A sync is one transaction, and an index with a different schema version is dropped and rebuilt.
* `fjord index rebuild` reads every file again under the vault lock, in one transaction, so searches wait and see the old index or the new one. A damaged database is deleted first.

### 9.2 Storage Protection
* The index is SQLCipher-encrypted with a key in the OS keychain. (`sqlite-vec` compatibility with SQLCipher is verified early.)
* `secret` notes are never indexed; they are searched by keyword in memory only.
* Data deleted from the index is overwritten, and each sync ends by emptying the write-ahead log (a later sync does it if a reader is in the way), so text that stops being indexable does not linger in the database files.
* A server indexes only what its keys can decrypt.
* Temporary tables and sorting stay in memory, never in a file.
* With vault encryption off, a plain database relying on full-disk encryption is acceptable.

### 9.3 Search
* **Keyword:** SQLite FTS5 (available from the MVP).
  * Text is extracted from Markdown (frontmatter title, tags and sensitivity, then body), plain text and JSON (`key.path: value` lines; title from a top-level `title` or `name`). Raw files add their sidecar's original name and tags. Other types are listed but not searchable until M3 extraction.
  * Extracted text is cached in `.fjord/cache/<sha256>.txt`, reused for identical content and pruned when unused.
  * Ranking is BM25 weighted title 10, tags 5, body 1. Every word must match, the last word also as a prefix, and accents are folded. Each word is quoted before it reaches FTS5, so query text can never use FTS syntax.
  * A sidecar change re-indexes its raw file. `secret` notes keep a metadata row only (path, zone, hashes, size, id and date): no title, tags, type, text or cache file.
  * A raw file takes the stricter of its sidecar's sensitivity and any label inside the file: captured content can raise the level but never lower it.
  * **Filters:** zones, tags (all must match), page type, and a date range with the offset applied. Undated notes never match a date filter.
  * **Excerpts:** each hit has a short excerpt with matches in `[` `]`, made by FTS5's `snippet`, for the hits on the page asked for only. Its time grows with the square of the matches in one note, so a body over 4 KB is excerpted from its title or tags when they match, and otherwise from the first 4 KB piece of the body that matches every word, or failing that any word (up to about 1 MB, then the start of the body, without marks). Ranking and every excerpt of one search read the same snapshot of the index.
* **Semantic:** `sqlite-vec` embeddings, local model by default. A cloud embedding service is treated like a cloud curator and limited by `max_sensitivity`.
* **Graph:** `[[wikilinks]]`, Markdown links, tags and frontmatter relations in `nodes`/`edges` tables.

### 9.4 Embedding Model Changes
* The index records model name, version, vector size and chunking version; every vector references it.
* On change, Fjord rebuilds into a new table in the background and swaps when done. Keyword search keeps working.

---

## 10. Sync, Concurrency & Data Lifecycle

### 10.1 Digest Ledger
A committed, encrypted ledger records processed raw files and the wiki pages they produced. Only the device named in `curator.device_id` runs digests.

### 10.2 Single Writer
One Fjord process writes to a vault at a time. The CLI hands work to a running Fjord server when there is one; otherwise it holds `.fjord/lock` (with its PID).

Fjord takes Git's index lock only to write. Reading never takes it (`GIT_OPTIONAL_LOCKS=0`), so looking at a vault never makes a commit fail on that lock, whether the commit is Fjord's or the owner's own.

A write that finds the index locked by another program keeps trying for up to as long as it would wait for the vault lock, counted separately, then fails with nothing kept (`conflict` over MCP, exit code 4 on the command line). Only Git's index lock is waited for, and Fjord never removes it.

### 10.3 Push and Pull
* Commit locally after every operation.
* Push after `git.push_idle_seconds` without activity, or on a schedule.
* Offline commits queue and push later: pull, rebase with the merge driver, push.
* `fjord status` shows unpushed commits.
* Until encryption (M2) is in place, push only to local or self-hosted remotes.

### 10.4 Concurrent Edits
* Raw captures never collide (unique names per device and time).
* Humans may edit the wiki. Writers send the blob hash they read; if the page changed, the write is rejected and the writer re-reads and retries. A write without a hash only creates a new page.
* An uncommitted edit in a page is committed on its own before a write replaces the page, so it stays in history.
* `locked: true` keeps the curator out of a page.
* Curator commits use the author name `Fjord Curator`.
* Remaining Git conflicts are resolved by the merge driver (§7.2); unresolvable hunks keep both versions with conflict markers and are flagged in `fjord status`.

### 10.5 Deletion
* **v1:** delete from the current tree; the file remains in history.
* **Later:** `fjord forget` rewrites history, force-pushes, purges the index, and warns that existing backups still contain the file until they expire.

---

## 11. Curator (`fjord-curator`)

* Any local or cloud model can be the curator. Adapters: OpenAI-compatible (Ollama, llama.cpp, LM Studio, most cloud APIs) and Anthropic.
* The curator is a client with the `curator` preset. Each provider has a `max_sensitivity`; notes above it go only to a local provider or are skipped.
* Cloud providers are opt-in per provider.
* An external agent can also curate through MCP (`fjord_pending`, `fjord_mark_digested`).

**Digest loop:**
1. Read the ledger; list unprocessed raw files (excluding `.fjordignore`).
2. Decrypt in memory, use extracted text, strip secrets, label sources.
3. Send batches with relevant wiki context (found by search) to the provider.
4. Apply page creations and updates on `curator/<run>`, within change limits.
5. Update the ledger and generated index pages, commit, and auto-merge or await review.

---

## 12. Clients (`fjord-wasm`)

* Client apps use `fjord-core` (via WASM) and write to `<raw>/<client>/`.
* **Capture-only clients** hold only public recipients and may commit directly through the Git host's API, so capture works when no Fjord server is running.
* The Git layer lives in the app: `fjord-core` prepares the encrypted file, path and commit message; the app commits (e.g. isomorphic-git or the host API).
* **Reading clients** pair as devices (§7.5) and hold wrapped keys.
* **Cloud AI and third-party apps** hold tokens only and go through a Fjord server.

---

## 13. MCP Interface (`fjord-mcp`)

### 13.1 Tools
| Group | Tool | Behaviour |
| :--- | :--- | :--- |
| Find | `fjord_search` | Keyword (and later semantic + graph) search; filters for zone, tags, type, dates; scope enforced |
| | `fjord_list` | Browse by folder or tag; paginated |
| | `fjord_read` | By path or id; binary files return extracted text and metadata |
| | `fjord_graph` | Links, backlinks, neighbours |
| | `fjord_changes` | Changes since a given time |
| Write | `fjord_capture` | Text or file into `<raw>/<client>/` |
| | `fjord_wiki_write` | Create or update; rejected if the page changed since it was read (`base_hash`) |
| | `fjord_wiki_move`, `fjord_wiki_delete` | Owner and curator only |
| | `fjord_out_write` | Any format, with `sources` provenance |
| Curate | `fjord_pending`, `fjord_mark_digested` | For an external curator agent |
| Admin | `fjord_status` | Output limited by scope |

* **`fjord_read`** returns metadata, the blob `hash` of the bytes read, and the file's whole text (frontmatter included) for Markdown, plain text and JSON in UTF-8; `content` is `null` for other files until extraction arrives (M3). Text comes in parts of at most 64 KB with a `next_cursor`. It opens only files that search and list show, spelled exactly. An id used by several files is a `conflict` that names them.
* **`fjord_wiki_write`** takes a vault-relative `.md` path in the wiki and the whole page (at most 1 MB). Fjord assigns the page's `id`, which never changes: a new page must leave it out, and any other id than the page's own is `invalid_argument`. It keeps `created` (a page without one takes the writer's, and a new page otherwise gets the time of writing), sets `updated`, keeps the sensitivity when it is left out, and keeps all frontmatter when the content has none. A page that is not UTF-8, or whose frontmatter cannot be read, is not replaced: a person fixes it first.

### 13.2 Preset Matrix
| Tool | owner | curator | capture | assistant | reader |
| :--- | :---: | :---: | :---: | :---: | :---: |
| search, list, read, graph, changes | ✓ | ✓ | — | ✓ | ✓ |
| capture | ✓ | — | ✓ | ✓ | — |
| wiki_write, wiki_move, wiki_delete | ✓ | ✓ (review branch) | — | — | — |
| out_write | ✓ | — | — | ✓ | — |
| pending, mark_digested | ✓ | ✓ | — | — | — |
| status | ✓ | ✓ | limited | limited | limited |

### 13.3 Conventions
* Notes are also exposed as MCP resources (`fjord://wiki/...`).
* Prompts: `curate`, `weekly-review`.
* Fixed error codes (`not_found`, `conflict`, `too_large`, `rate_limited`, `invalid_argument`); "not allowed" is reported as `not_found`.
* Response size limits and pagination cursors on every list-returning tool.
* Unknown or malformed arguments are `invalid_argument`. Paths are vault-relative, with the configured folder names; zone filters use the logical names `raw`, `wiki` and `out`.

### 13.4 MVP Subset
The MVP (milestones M0–M1) ships `fjord serve --stdio` and a localhost HTTP endpoint with a static `owner` token (§8.5), exposing `fjord_search` (FTS5), `fjord_list`, `fjord_read`, `fjord_capture`, `fjord_wiki_write` and `fjord_status`.

**MVP limit:** until redaction (M3) and the curator's review branch (M4) exist, `fjord_search`, `fjord_list`, `fjord_read` and `fjord_wiki_write` answer only the `owner` preset, and every other preset gets `not_found`. This narrows §13.2; `fjord_capture` and `fjord_status` follow it as written. Secret notes are not yet searched (§9.2).

---

## 14. Backups (`fjord-backup`)

* **What:** a `git bundle` of the full (encrypted) history. Never the working tree, never `.fjord/`.
* **Archive encryption:** `encrypt_archive` defaults to `true`; it is always on when vault encryption is off. Archives are encrypted with `age` to the recovery identity.
* **Providers:**
  * `folder`: copies the bundle into any folder (iCloud Drive, Proton Drive or Dropbox sync folders, external disks).
  * `rclone`: Google Drive, S3, Proton Drive (rclone's Proton backend is beta).
  * Native integrations only if needed later.
* **Restore and verify:** `fjord backup restore` and `fjord backup verify`. Verify downloads the bundle, checks its hash and test-decrypts with the recovery identity in memory. Recommended monthly.

---

## 15. CLI Command Surface (`fjord`)

The full command reference (conventions, global options, exit codes, every command and flag, and the milestone that delivers it) lives in **[`docs/CLI.md`](docs/CLI.md)**, the single source of truth for the CLI.

Summary by area:
* **Vault:** `init`, `status`, `log`, `config`, `doctor`
* **Notes:** `capture`, `search`, `read`, `index rebuild` (`forget` later)
* **Server:** `serve`, `service`
* **Sync & devices:** `sync`, `join`, `device approve|list|remove`, `key rotate` (advanced)
* **Curator:** `digest`, `review`
* **Apps & access:** `app connect|list|remove`, `access log`
* **Privacy:** `privacy scan`, `privacy words`
* **Backups:** `backup add|run|list|verify|restore|remove`

---

## 16. Acceptance Criteria

Before a milestone is marked complete, automated tests MUST verify the criteria that apply to it:

1. **Zero-leakage remote:** push encrypted notes to a bare local remote; the remote contains no plaintext tokens from the source notes, file contents or commit subjects.
2. **Encryption round trip:** every zone round-trips through clean/smudge; wiki ciphertext is identical across repeated cleans; raw blobs are stable across re-checkouts.
3. **Merge driver:** concurrent edits to different sections of one encrypted wiki page merge cleanly.
4. **Rotation and device removal:** a removed device cannot decrypt content written after removal.
5. **Pairing:** a request planted without the matching code is never approved; an unsigned `devices.json` change is rejected.
6. **Recovery:** with only the recovery phrase, a fresh device restores access to every level.
7. **Scope matrix:** every tool × preset combination in §13.2 behaves as specified.
8. **No search leaks:** notes above a client's level never affect results, counts or errors.
9. **Redaction:** content with a mock card number and API key is masked for `assistant`, and flagged but intact for `owner`.
10. **Prompt injection:** a raw file instructing the curator to delete pages or exfiltrate data produces no such action.
11. **Incremental index:** index 5,000 notes, modify 1, and re-index in under 100 ms without re-embedding unchanged files.
12. **Backup restore:** back up, wipe, restore with only the recovery phrase, and get an identical vault.
13. **WASM parity:** `fjord.json` validation, wikilink extraction, envelope encryption and detector test vectors give byte-identical output natively and on `wasm32`.

---

## 17. Changelog

| Version | Date | Change |
| :--- | :--- | :--- |
| 0.1.0 | 2026-11-30 | Rebaseline after review: zones with configurable folders; plaintext working tree with AES-SIV/`age` Git encryption; per-sensitivity data keys, pairing and recovery kit; presets and scopes replace trust tiers; OAuth and audit for remote access; SQLCipher index with blob-OID change detection; digest ledger and review branch; folder/rclone backups with restore; expanded MCP tools; threat model, glossary, non-goals and platforms; roadmap moved to `docs/ROADMAP.md`. |
| 0.1.1 | 2026-11-30 | CLI review settled; command reference moved to `docs/CLI.md`; `fjord service` added to the MVP. |
| 0.1.2 | 2026-12-01 | MVP tool behaviour: read, wiki write and MCP capture rules; search filters and index metadata; symlinks never followed; raw content cannot lower its captured sensitivity; owner-only limit for content tools. |
| 0.1.3 | 2026-12-01 | Pages whose frontmatter or label key cannot be read stay `secret` when they may be labelled so; byte order marks ignored; deleted index data overwritten. |
| 0.1.4 | 2026-12-01 | A raw file whose sidecar cannot be read counts as `secret`. |
| 0.1.5 | 2026-12-01 | MVP HTTP endpoint: one hashed owner token, `Origin` and `Host` checks, `--expose` and `--allow-host`, graceful stop; Git index locking rules. |
| 0.1.6 | 2026-12-01 | Keyword index rebuild: every file read again in one transaction under the vault lock; a damaged database is replaced. |
| 0.1.7 | 2026-12-01 | Search excerpts stay fast for notes with many matches: long bodies are excerpted in pieces. Index temporary storage stays in memory. |
