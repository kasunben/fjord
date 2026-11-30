# Contributing to Fjord

Thank you for contributing to **Fjord**. This guide explains how changes enter `develop` and how releases are promoted into `main` across human contributors and AI coding agents (Claude Code, Codex, Antigravity, OpenCode, and Open WebUI).

Read [`AGENTS.md`](AGENTS.md), [`docs/SPEC.md`](docs/SPEC.md), and [`docs/development-workflow.md`](docs/development-workflow.md) before starting work.

---

## Contents

- [Development Setup](#development-setup)
- [Branching, Commits & Release Promotions](#branching-commits--release-promotions)
- [Pull Requests & Verification](#pull-requests--verification)
- [Proposals, RFCs & ADRs](#proposals-rfcs--adrs)
- [Contributor Expectations](#contributor-expectations)

---

## Development Setup

### Prerequisites
* **Rust Toolchain:** Stable `rustc` and `cargo` (`rustfmt`, `clippy`), plus the WebAssembly target:
  ```bash
  rustup target add wasm32-unknown-unknown
  ```
* **Optional External Tools (for specific features/tests):**
  * `proton-drive` CLI (for testing `fjord-backup` Proton Drive integration)
  * `gh` CLI (for creating draft PRs and promotions)

### Local Bootstrap
```bash
git clone <your-fjord-repo-url>
cd fjord
git switch develop
cargo check --workspace
cargo check --target wasm32-unknown-unknown -p fjord-core
```

Configure Git hooks (recommended) to run formatting, lints, `wasm32` check, and mirrored skill parity checks before pushing:
```bash
git config core.hooksPath .githooks
```

---

## Branching, Commits & Release Promotions

### Branches

| Branch | Purpose & Policy |
| :--- | :--- |
| `develop` | Primary integration branch. All feature, fix, and chore PRs target `develop`. Never force-push or delete. |
| `main` | Protected release branch. Updated only via promotion pull requests from `develop` using a **merge commit**. |

### Getting Changes into `develop`
1. **Feature / Fix / Docs / Chore Branch (Recommended):**
   ```bash
   git switch develop && git pull
   git switch -c feat/my-change
   # implement, verify, commit
   git push -u origin feat/my-change
   ```
   Open a **draft PR** targeting `develop` and merge via **rebase and merge** once reviewed and green.
2. **Direct on `develop`:** Permitted only for small, low-risk changes by a maintainer on an up-to-date `develop` branch after passing local verification.

### Promoting `develop` into `main`
* Open a PR from `develop` into `main` summarizing the included changes, bumped versions, and release notes.
* Merge into `main` using a **merge commit** (the one place merge commits are used) and tag the release commit (e.g., `v0.1.0`).
* Fast-forward or sync `develop` afterward so `develop` stays aligned with `main` without rewriting history.

### Branch Prefixes & Commit Messages
* **Branch prefixes:** `feat/`, `fix/`, `docs/`, `chore/`
* **Commit format:** `type(scope): summary` (imperative mood, under 72 characters), e.g.:
  * `feat(core): add age envelope encryption for note payloads`
  * `fix(mcp): redact PII before serializing low-trust responses`
  * `docs(workflow): add token-efficiency rules for multi-agent runs`
* Include a concise body explaining *why* and what verification ran.
* When an AI agent assists with code or docs, include a co-author trailer when appropriate, such as:
  * `Co-Authored-By: Claude Code <noreply@anthropic.com>`
  * `Co-Authored-By: OpenAI Codex <noreply@openai.com>`

---

## Pull Requests & Verification

* **One Logical Change per PR:** Keep diffs focused on a single task or workstream leg.
* **Draft First:** Agent-created PRs should always open as **drafts** (`gh pr create --draft`) until human review is ready.
* **Spec & Doc Sync:** If a change alters behavior, schemas (`fjord.json`), CLI flags, or MCP tools, update `docs/SPEC.md` and relevant roadmap/epic docs in the same PR.
* **Mirrored Skills Sync:** If editing `.agents/skills/` or `.claude/skills/`, mirror changes to the counterpart directory so both stay byte-identical (`./scripts/check-skills-sync.sh`).
* **Required Verification Checks:**
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo check --target wasm32-unknown-unknown -p fjord-core
  ./scripts/check-skills-sync.sh
  ```

---

## Proposals, RFCs & ADRs

* **Quick Ideas / Bugs:** Open an issue with clear reproduction steps or expected behavior.
* **Exploratory Investigations:** Add a short research note under `docs/research/` before committing to an implementation.
* **Major Design Changes:** Write an **RFC** in `docs/rfcs/` covering motivation, design, alternatives, trade-offs, and security/privacy impact (`fjord-core` WASM impact, encryption, PII/trust tiers).
* **Settled Decisions:** Record lasting architectural choices and rejected alternatives as an **ADR** in `docs/adrs/`.

---

## Contributor Expectations

By submitting a contribution to **Fjord**, you agree that your work may be distributed under the repository's license and that you have verified your changes do not introduce plaintext secret/PII leaks, break `wasm32-unknown-unknown` compatibility in `fjord-core`, or weaken trust-tier enforcement in `fjord-mcp`.