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

When triggered on `main` or an eligible `develop -> main` PR, the pipeline executes the same checks enforced locally by `/fj-verify` and `/fj-security-check`:

1. **Formatting (`fmt`):**
   ```bash
   cargo fmt --all -- --check
   ```
2. **Linting (`clippy`):**
   ```bash
   cargo clippy --workspace --all-targets -- -D warnings
   ```
3. **WASM Purity Gate (`wasm32`):**
   ```bash
   cargo check --target wasm32-unknown-unknown -p fjord-core
   cargo test --target wasm32-unknown-unknown -p fjord-core
   ```
4. **Workspace Test Suite (`test`):**
   ```bash
   cargo test --workspace
   ```
   *(Includes zero-plaintext encrypted remote tests, preset/scope enforcement and redaction tests, and incremental SQLite indexing tests.)*
5. **Mirrored Agent Skills Parity (`skills-sync`):**
   ```bash
   ./scripts/check-skills-sync.sh
   ```

---

## 3. GitHub Actions Workflow Reference (`.github/workflows/ci.yml`)

All workflow files in `.github/workflows/` must implement the trigger matrix above using event filters and job-level `if` guards:

```yaml
name: CI

on:
  push:
    branches:
      - main
  pull_request:
    branches:
      - main
    types:
      - opened
      - reopened
      - synchronize
      - ready_for_review
      - unlabeled

concurrency:
  group: ci-${{ github.ref }}
  cancel-in-progress: true

jobs:
  verify:
    if: >-
      (github.event_name == 'push' &&
       github.ref == 'refs/heads/main' &&
       !contains(github.event.head_commit.message, '[skip ci]') &&
       !contains(github.event.head_commit.message, '[ci skip]')) ||
      (github.event_name == 'pull_request' &&
       github.base_ref == 'main' &&
       github.head_ref == 'develop' &&
       github.event.pull_request.draft == false &&
       !contains(github.event.pull_request.labels.*.name, 'skip-ci') &&
       !contains(github.event.pull_request.title, '[skip ci]'))
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy
          targets: wasm32-unknown-unknown
      - uses: Swatinem/rust-cache@v2
      - run: cargo fmt --all -- --check
      - run: cargo clippy --workspace --all-targets -- -D warnings
      - run: cargo check --target wasm32-unknown-unknown -p fjord-core
      - run: cargo install wasm-bindgen-cli --version 0.2.129 --locked
      - run: cargo test --target wasm32-unknown-unknown -p fjord-core
      - run: cargo test --workspace
      - run: ./scripts/check-skills-sync.sh
```

### Key Workflow Notes
* **Draft & Label Transitions:** Listening to `ready_for_review` and `unlabeled` ensures CI starts automatically as soon as a `develop -> main` PR is marked ready or has `skip-ci` removed.
* **Strict Head Branch Check (`github.head_ref == 'develop'`):** Guarantees that stray PRs opened directly from a `feat/*` branch into `main` will not bypass `develop` or trigger release CI.