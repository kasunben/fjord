# Contributing to Fjord

Thank you for contributing to **Fjord**. This guide explains how changes enter `develop` and how releases are promoted into `main` across human contributors and AI coding agents (Claude Code, Codex, Antigravity, OpenCode, and Open WebUI).

Read [`AGENTS.md`](AGENTS.md), [`SPEC.md`](SPEC.md), [`docs/development-workflow.md`](docs/development-workflow.md), and [`docs/ci.md`](docs/ci.md) before starting work.

## Contents

* [Development Setup](#development-setup)
* [Branching, Naming & Release Promotions](#branching-naming--release-promotions)
* [Commit Conventions (Conventional Commits v1.0.0)](#commit-conventions-conventional-commits-v100)
* [Pull Requests, Verification & CI Policy](#pull-requests-verification--ci-policy)
* [Proposals, RFCs & ADRs](#proposals-rfcs--adrs)
* [Contributor Expectations](#contributor-expectations)

## Development Setup

### Prerequisites

* **Rust Toolchain:** Stable `rustc` and `cargo` (`rustfmt`, `clippy`), plus the WebAssembly target:

  ```bash
  rustup target add wasm32-unknown-unknown
  ```

* **WebAssembly test runner:** `wasm-bindgen-test-runner`, matching the `wasm-bindgen` version in `Cargo.lock` (currently 0.2.129). `.cargo/config.toml` uses it to run `fjord-core` tests on `wasm32` under Node.js:

  ```bash
  cargo install wasm-bindgen-cli --version 0.2.129 --locked
  ```

* **Optional External Tools (for specific features/tests):**
  * `rclone` (for testing the `fjord-backup` rclone provider)
  * `gh` CLI (for creating draft PRs and release promotions)

### Local Bootstrap

```bash
git clone <your-fjord-repo-url>
cd fjord
git switch develop
cargo check --workspace
cargo check --target wasm32-unknown-unknown -p fjord-core
```

Enable the repository hooks (required) — the only enforcement point, since CI never runs on `develop` or draft PRs:

```bash
git config core.hooksPath .githooks
```

* `commit-msg` refuses objectively broken commits: a header outside Conventional Commits v1.0.0 (unknown type, over 72 chars, uppercase start, trailing period), a `!` without a matching `BREAKING CHANGE:` footer, or a malformed `Co-Authored-By:` trailer. Softer norms—missing body, missing trailer—print as notes, and human-only commits need no trailer at all.
* `pre-push` hard-fails on `cargo fmt --all -- --check` or `.agents/`-vs-`.claude/` skill drift, and reminds you the full `/fj-verify` (clippy, tests, wasm32) still belongs before merging to `develop`.

## Branching, Naming & Release Promotions

### Protected Branch Model

| Branch | Role & Protection Policy |
| :--- | :--- |
| `main` | **Protected release branch** dedicated exclusively to stable releases. Never push directly or open feature PRs against `main`. Updated only via promotion PRs from `develop` using a **merge commit**. |
| `develop` | **Permanent active integration branch.** All working branches MUST be cut from an up-to-date `develop` and merged back into `develop`. Never delete or force-push `develop`. |

### Working Branch Naming Convention

Every working branch cut from `develop` MUST follow `<type>/<short-kebab-slug>` (lowercase, hyphen-separated):

| Prefix | Purpose | Example |
| :--- | :--- | :--- |
| `feat/` | New features, crates, CLI commands, or MCP tools | `feat/m0-t01-cargo-workspace` |
| `fix/` | Bug fixes, security patches, or privacy regressions | `fix/mcp-pii-redaction-bypass` |
| `docs/` | Documentation, `SPEC.md`, RFCs, ADRs, or skill guides | `docs/ci-trigger-matrix` |
| `chore/` | Tooling, dependencies, scripts, or skill sync maintenance | `chore/sync-claude-skills` |
| `refactor/` | Internal code restructuring with no behavior change | `refactor/vault-error-types` |
| `test/` | Test suites, fixtures, or integration harnesses | `test/wasm-sync-roundtrip` |
| `ci/` | GitHub Actions workflow or release gate updates | `ci/main-release-gate` |

### Getting Changes into `develop`

1. **Working Branch (Required for Agents & Standard PRs):**

   ```bash
   git switch develop && git pull
   git switch -c feat/my-change
   # implement, verify locally, commit
   git push -u origin feat/my-change
   ```

   Open a **draft PR** targeting `develop` and merge via **rebase and merge** once reviewed and locally verified.

2. **Direct on `develop`:** Permitted only for small, low-risk changes by a maintainer on an up-to-date `develop` branch after passing local verification.

### Promoting `develop` into `main`

* Open a PR from `develop` into `main` summarizing the included changes, bumped versions, and release notes.
* Ensure the PR is marked **Ready for review** and does **not** carry the `skip-ci` label so full CI executes and passes.
* Merge into `main` using a **merge commit** (the only place merge commits are used).
* To release, tag the merge commit with `scripts/release.sh tag X.Y.Z` (tag `fjord-cli-vX.Y.Z`), never by hand: it first checks that CI passed on that commit. See [`RELEASING.md`](RELEASING.md).
* Sync `develop` afterward so `develop` stays aligned with `main` without rewriting history.

## Commit Conventions (Conventional Commits v1.0.0)

All commits and PR titles MUST follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):

```text
<type>[optional (<scope>)][optional !]: <description>

[optional body]

[optional footer(s)]
```

### Allowed Types

* `feat`: A new feature or user-facing capability (correlates with `MINOR` in SemVer)
* `fix`: A bug fix or security/privacy patch (correlates with `PATCH` in SemVer)
* `docs`: Documentation-only changes (`README`, `SPEC.md`, `AGENTS.md`, `skills`)
* `chore`: Maintenance tasks, dependency updates, scripts, or repo housekeeping
* `refactor`: Code change that neither fixes a bug nor adds a feature
* `test`: Adding missing tests or correcting existing tests
* `ci`: Changes to CI configuration files and scripts (`.github/workflows/`, `docs/ci.md`)
* `perf`: Code change that improves performance or reduces memory/token overhead
* `build`: Changes that affect the Cargo build system or external dependencies
* `style`: Formatting or whitespace changes (`cargo fmt`) with no semantic effect
* `revert`: Reverts a previous commit

### Recommended Scopes

Use a concise crate or subsystem scope when applicable: `core`, `git`, `index`, `mcp`, `backup`, `cli`, `wasm`, `crypto`, `privacy`, `skills`, `ci`, `docs`.

### Formatting & Breaking Change Rules

1. **Header length:** Keep the first line $\le 72$ characters, written in imperative mood, lowercase description, with no trailing period.
2. **Breaking changes:** Append `!` before `:` (e.g., `feat(mcp)!: require signed capability tokens`) and include a `BREAKING CHANGE: <explanation>` footer (correlates with `MAJOR` in SemVer).
3. **Body & Co-Authorship:** Include a concise body explaining *why* and what verification ran. Every agent-assisted commit ends with exactly one trailer:

   ```text
   Co-Authored-By: <Harness> + <Model> <noreply@<harness-home-domain>>
   ```

   Use the exact harness and model names the session reports about itself; fall back to `noreply@localhost` for a harness with no home domain. Examples:
   * `Co-Authored-By: Claude Code + Claude <noreply@anthropic.com>`
   * `Co-Authored-By: OpenAI Codex + GPT-5 <noreply@openai.com>`
   * `Co-Authored-By: Pi + Qwen3.8-Flash-Next <noreply@pi.dev>`

   The matching PR body ends with `🤖 Generated with <Harness> + <Model>`.

### Examples

```text
feat(core): add age envelope encryption for note payloads
fix(mcp): redact PII before serializing assistant responses
docs(ci): document main and develop-to-main CI trigger matrix
feat(core)!: switch vault manifest format to fjord.json v2

BREAKING CHANGE: existing v1 manifests require running `fjord migrate`.
```

## Pull Requests, Verification & CI Policy

### Local & Agent Verification (Required Before Merging to `develop`)

Because CI does not run on `develop` or feature branches, contributors and agents must run all verification checks locally (`/fj-verify`) before pushing or merging into `develop`:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --target wasm32-unknown-unknown -p fjord-core
cargo test --target wasm32-unknown-unknown -p fjord-core
./scripts/check-skills-sync.sh
```

### CI Pipeline & Release Gates

* **When CI Runs:** CI triggers **only** on commits to `main` and on **non-draft** PRs from `develop` $\rightarrow$ `main` that do not carry `skip-ci` or `[skip ci]`.
* **When CI Skips:** Commits to `develop`, feature branches, PRs targeting `develop`, **Draft PRs**, and any PR labeled `skip-ci` (even if marked ready for review) never trigger CI jobs.
* **Release Gate:** Remove `skip-ci` before merging a `develop` $\rightarrow$ `main` promotion PR so full CI validates the release.
* See [`docs/ci.md`](docs/ci.md) for the complete trigger matrix, job stages, and `.github/workflows/ci.yml` reference, and [`RELEASING.md`](RELEASING.md) for cutting a release.
* **Changelog:** user-visible changes add a line under `## [Unreleased]` in [`CHANGELOG.md`](CHANGELOG.md).

### PR Hygiene

* **One Logical Change per PR:** Keep diffs focused on a single task or workstream leg.
* **Draft First:** Agent-created PRs always open as **drafts** (`gh pr create --draft --base develop`) until human review is ready.
* **Spec & Skill Parity:** Update `SPEC.md`, `docs/CLI.md` (for CLI changes), and roadmap/epic docs in the same PR when behavior changes, and keep `.agents/skills/` and `.claude/skills/` byte-identical (`./scripts/check-skills-sync.sh`).

## Proposals, RFCs & ADRs

* **Quick Ideas / Bugs:** Open an issue with clear reproduction steps or expected behavior.
* **Exploratory Investigations:** Add a short research note under `docs/research/` before committing to an implementation.
* **Major Design Changes:** Write an **RFC** in `docs/rfcs/` covering motivation, design, alternatives, trade-offs, and security/privacy impact (`fjord-core` WASM impact, encryption, PII/access scopes).
* **Settled Decisions:** Record lasting architectural choices and rejected alternatives as an **ADR** in `docs/adrs/`.

## Contributor Expectations

By submitting a contribution to **Fjord**, you agree that your work may be distributed under the repository's license and that you have verified your changes do not introduce plaintext secret/PII leaks, break `wasm32-unknown-unknown` compatibility in `fjord-core`, or weaken scope enforcement in `fjord-mcp`.