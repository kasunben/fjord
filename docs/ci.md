# Fjord — CI Pipeline Specification

This document defines when Continuous Integration (CI) runs in **Fjord**, how unnecessary pipeline runs are prevented, and what gates a release promotion from `develop` into `main`.

* **Branching & PR Policy:** See [`CONTRIBUTING.md`](../CONTRIBUTING.md)
* **Local & Agent Verification (`/fj-verify`):** See [`docs/development-workflow.md`](development-workflow.md)

---

## 1. CI Trigger & Skip Rules (Strict Matrix)

To avoid wasted runner minutes and noisy status checks during active development, CI is restricted strictly to release-bound changes on `main`:

| Event / Context | CI Runs? | Rule & Rationale |
| :--- | :--- | :--- |
| **Push / commit directly on `main`** | **Yes** | Runs full CI (unless commit message contains `[skip ci]` or `[ci skip]`). |
| **PR from `develop` $\rightarrow$ `main` (Ready for review)** | **Yes** | Runs full CI as the mandatory release gate before merge commit into `main`. |
| **PR from `develop` $\rightarrow$ `main` (Draft)** | **No** | Draft PRs never trigger CI. |
| **Any PR with `skip-ci` label (or `[skip ci]`)** | **No** | Prevents CI execution even when the PR is marked ready for review. |
| **Push / commit on `develop`** | **No** | `develop` relies on local `/fj-verify` and pre-push checks prior to PR merge. |
| **Push / commit on `feat/*`, `fix/*`, `docs/*`, `chore/*`** | **No** | Feature and task branches never trigger CI on push. |
| **Any PR targeting `develop`** | **No** | Feature/leg PRs into `develop` are gated locally via `/fj-verify` and human review. |

> **Release Gate Invariant:** Before merging a `develop -> main` promotion PR, remove any `skip-ci` label so full CI executes and passes on the promotion head commit.

---

## 2. CI Pipeline Jobs

When triggered on `main` or an eligible `develop -> main` PR, a `gate` job applies the matrix above and every other job needs it, so a draft or skipped PR runs nothing. The jobs run the checks enforced locally by `/fj-verify` and `/fj-security-check`, plus the ones a release depends on:

| Job | Checks |
| :--- | :--- |
| `lint` | `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `./scripts/check-skills-sync.sh`; `shellcheck` on `scripts/` and `.githooks/` |
| `test` | `cargo test --workspace --locked` on `ubuntu-24.04` and `macos-26` (systemd and launchd paths differ) |
| `wasm` | `cargo check` and `cargo test` for `fjord-core` on `wasm32-unknown-unknown` (WASM purity gate); the test runner's version is read from `Cargo.lock` |
| `msrv` | `cargo check --workspace --all-targets` on the `rust-version` declared in `Cargo.toml` |
| `musl` | Static `fjord` builds for `x86_64`/`aarch64-unknown-linux-musl` on the same runners as the release, checked to be static and to run |
| `package` | `cargo publish --workspace --dry-run` and `cargo doc --workspace --no-deps` with `-D warnings`, so the crates stay publishable |
| `deny` | `cargo deny check`: advisories, licences, sources and bans per [`deny.toml`](../deny.toml) |

---

## 3. Workflows

| Workflow | Trigger | Notes |
| :--- | :--- | :--- |
| [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) | The matrix in §1 | Written by hand. `scripts/release.sh tag` requires it to have passed on the exact `main` commit being tagged. |
| [`.github/workflows/fjord-cli-release.yml`](../.github/workflows/fjord-cli-release.yml) | Push of a `fjord-cli-vX.Y.Z` tag only | **Generated** by `dist generate` from [`dist-workspace.toml`](../dist-workspace.toml); never edit by hand. Builds the binaries, creates the GitHub release and updates the Homebrew tap. See [`RELEASING.md`](../RELEASING.md). |

### Key Workflow Notes
* **Draft & Label Transitions:** Listening to `ready_for_review` and `unlabeled` ensures CI starts automatically as soon as a `develop -> main` PR is marked ready or has `skip-ci` removed.
* **Strict Head Branch Check (`github.head_ref == 'develop'`):** Guarantees that stray PRs opened directly from a `feat/*` branch into `main` will not bypass `develop` or trigger release CI.
* **No scheduled runs:** a new advisory in a dependency is found at the next promotion, not between them. Add a `schedule` trigger to the `deny` job if that gap matters more than the quiet.
