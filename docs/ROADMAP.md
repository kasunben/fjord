# Fjord — Roadmap

Milestones, task IDs and status for building Fjord as specified in [`SPEC.md`](../SPEC.md).

* **Task IDs:** `<milestone>.<task>`, e.g. `0.3` is milestone M0, task 3. Branch slugs use `m<milestone>-t<task>-<slug>`, e.g. `feat/m0-t03-vault-init`.
* **Status:** a completed task is marked `✅` here and in its epic heading (`#### ✅ 0.3 — ...`).
* **CLI:** commands and the milestone that ships each one are listed in [`CLI.md`](CLI.md).
* **Epics:** each milestone has an epic file in [`docs/epics/`](epics/). Epic files for later milestones are written when the milestone starts.

## MVP Boundary

**The MVP is M0 + M1**: a local, unencrypted vault on macOS and Linux with a working MCP server (stdio and localhost HTTP, runnable as a background service) so it can be test-run with real agents. Until M2 lands, push only to local or self-hosted remotes.

## Milestones

| Milestone | Goal | Epic | Spec |
| :--- | :--- | :--- | :--- |
| **M0** Foundation | Workspace, vault format, `init`, `capture`, `status`, local Git | [`m0-foundation.md`](epics/m0-foundation.md) | §5, §6, §10.2 |
| **M1** MCP MVP | Index with keyword search, MCP server with the MVP tool subset | [`m1-mcp-mvp.md`](epics/m1-mcp-mvp.md) | §9.1, §9.3, §13.4 |
| **M2** Encryption & keys | Envelopes, Git filters, merge driver, device keys, pairing, recovery, rotation, sync, SQLCipher | — | §7, §9.2, §10.3 |
| **M3** Extraction & privacy | PDF/OCR/Office extraction, embeddings, graph, detectors, entity recognition, word list | — | §6.4, §8.3, §9.3, §9.4 |
| **M4** Curator | Model adapters, digest ledger, review branch, generated index pages | — | §6.6, §8.4, §10.1, §11 |
| **M5** Remote access | Full preset matrix, OAuth 2.1, static tokens, rate limits, audit log | — | §8.2, §8.5, §13 |
| **M6** Backups | `folder` and `rclone` providers, restore, verify | — | §14 |
| **M7** WASM & apps | `fjord-wasm` package, capture app support | — | §12 |

## Tasks

| ID | Task | Status |
| :--- | :--- | :--- |
| 0.1 | Cargo workspace and crate skeletons | ✅ |
| 0.2 | `fjord.json` model, parser and `schemas/fjord-v1.json` | ✅ |
| 0.3 | `fjord init` with configurable zone folders | ✅ |
| 0.4 | Note format: wiki frontmatter and raw sidecar | ✅ |
| 0.5 | `fjord capture` with collision-free naming and size limit | ✅ |
| 0.6 | Local Git commits and single-writer lock | ✅ |
| 0.7 | `fjord status` and `fjord log` | ✅ |
| 0.8 | `fjord config get\|set` | ✅ |
| 0.9 | `fjord doctor` (baseline checks) | ✅ |
| 1.1 | Incremental index keyed by blob OID | ✅ |
| 1.2 | FTS5 keyword search and text extraction for md/txt/json | ✅ |
| 1.3 | MCP server over stdio (`owner` preset) | ✅ |
| 1.4 | MVP tools: search, list, read, capture, wiki_write, status | ✅ |
| 1.5 | Localhost HTTP endpoint with static owner token | ✅ |
| 1.6 | End-to-end test with an MCP client and Open WebUI | ✅ |
| 1.7 | CLI `search`, `read` and `index rebuild` | ✅ |
| 1.8 | `fjord service install\|uninstall\|status` (launchd, systemd) | ✅ |
