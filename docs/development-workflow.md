# Fjord — Development Workflow

This document defines how human developers and AI coding agents (**Claude Code, Codex, Antigravity, OpenCode, and Open WebUI**) execute tasks, maintain token efficiency, verify changes, and promote releases in **Fjord**.

* **Architecture & Schemas:** [`SPEC.md`](../SPEC.md)
* **Branching, Commits & PR Conventions:** [`CONTRIBUTING.md`](../CONTRIBUTING.md)
* **CI Pipeline & Release Trigger Rules:** [`docs/ci.md`](ci.md)
* **Agent Rules & Invariants:** [`AGENTS.md`](../AGENTS.md)

---

## 1. Protected Branch Model & Naming Conventions

Fjord uses a strict two-branch trunk model so active development never destabilizes releases and CI runs only when promoting to `main`:

| Branch | Role & Protection Rules |
| :--- | :--- |
| `main` | **Protected stable release branch.** Direct pushes and feature PRs against `main` are forbidden. Updated exclusively via `develop` $\rightarrow$ `main` promotion PRs using a **merge commit** and tagged for release (`fjord-cli-vX.Y.Z`, by `scripts/release.sh tag`; see [`RELEASING.md`](../RELEASING.md)). |
| `develop` | **Permanent active working branch.** Never deleted or force-pushed. All task, feature, bugfix, docs, refactor, test, and ci branches MUST be cut from an up-to-date `develop` and integrated back via **rebase and merge**. |

### Working Branch Naming (`<type>/<short-kebab-slug>`)
Every branch cut from `develop` MUST use lowercase kebab-case with a valid prefix (`feat/`, `fix/`, `docs/`, `chore/`, `refactor/`, `test/`, `ci/`), e.g., `feat/m0-t01-cargo-workspace` or `fix/mcp-pii-redaction`. See [`CONTRIBUTING.md`](../CONTRIBUTING.md) for the full prefix table.

### Commit Convention (Conventional Commits v1.0.0)
All commits and PR titles MUST follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):
* **Format:** `<type>[optional (<scope>)][optional !]: <description>` (`<= 72` chars, imperative mood, lowercase, no trailing period).
* **Types:** `feat`, `fix`, `docs`, `chore`, `refactor`, `test`, `ci`, `perf`, `build`, `style`, `revert`.
* **Breaking Changes:** Append `!` before `:` and add a `BREAKING CHANGE:` footer.

### Why CI Does Not Run on Feature Branches or `develop`
Per [`docs/ci.md`](ci.md), GitHub Actions CI triggers **only** on `main` commits and **ready (non-draft)** `develop` $\rightarrow$ `main` PRs that do not carry `skip-ci`. Because feature branches and `develop` do not trigger remote CI runners, **local verification (`/fj-verify`) is mandatory** before pushing or merging any PR into `develop`.

---

## 2. Task & Workstream Execution Lifecycle

Every implementation task follows five token-lean phases:

### Phase 1: Task Start (`/fj-task-start`)
1. Confirm an explicit task ID (e.g., `1.2`) or workstream leg (e.g., `workstream 0001 leg 1`)—never guess the next task.
2. Sync `develop` (`git switch develop && git pull`) and verify a clean working tree.
3. Read only the assigned task block in `docs/epics/<file>.md` (or `docs/workstreams/<file>.md`) and the specific sections of `SPEC.md` cited by that task.
4. Create `CURRENT_TASK.md` (`<= 100` lines, gitignored) capturing `Target`, `Branch`, `Spec sections`, `Goal`, `Deliverables`, and `Checklist`.
5. Branch from `develop` using `<type>/<short-kebab-slug>` (`feat/*`, `fix/*`, `docs/*`, `chore/*`, `refactor/*`, `test/*`, `ci/*`).
6. Output a concise 3–5 bullet implementation plan before editing files.

### Phase 2: Scoped Implementation
* Respect crate boundaries (`fjord-core` must remain `wasm32-unknown-unknown` pure with zero OS/FS/network I/O).
* Read only the 2–5 files directly relevant to the task; use targeted symbol searches (`rg`) rather than dumping whole crates.
* Run fast, targeted crate checks during iteration (`cargo check -p <crate>`, `cargo test -p <crate> <test_name>`).
* Commit logical checkpoints using **Conventional Commits v1.0.0**.

### Phase 3: Verification & Security Audit (`/fj-verify` & `/fj-security-check`)
Before committing or opening a PR, run the full local verification suite:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --target wasm32-unknown-unknown -p fjord-core
cargo test --target wasm32-unknown-unknown -p fjord-core
./scripts/check-skills-sync.sh
```

* If the diff touches `fjord-core` (crypto/privacy), `fjord-git`, `fjord-mcp`, `fjord-backup`, or CLI auth/keys, run `/fj-security-check` to verify zero-plaintext encrypted remotes, server-enforced scopes and redaction, safe `Command::args` execution, and zero PII/token logging.
* Agents report results as a compact **Pass/Fail Summary Table** rather than pasting raw compiler logs.

### Phase 4: Documentation & State Closeout (`/fj-update-task-docs`)
In the same PR, once checks pass:
1. Update `SPEC.md` if any configuration schema, MCP tool, or security behavior changed, and `docs/CLI.md` if any CLI command, flag, exit code, or output shape changed.
2. Mark the completed task row `✅` in `docs/ROADMAP.md` and update the heading (`#### ✅ <id> — ...`) in `docs/epics/<file>.md`.
3. Keep `.agents/skills/` and `.claude/skills/` byte-identical (`./scripts/check-skills-sync.sh`).
4. Delete `CURRENT_TASK.md` (`rm -f CURRENT_TASK.md`) so transient task state is never committed.

### Phase 5: Draft PR & Release Promotion (`/fj-create-pr`)
* **Feature / Leg PRs (`<type>/*` $\rightarrow$ `develop`):**
  * Push the branch (`git push -u origin HEAD`) and open a **draft PR** targeting `develop` (`gh pr create --draft --base develop`) with a Conventional Commits title (`<type>(<scope>): <summary>`).
  * Human reviewer marks ready and merges via **rebase and merge** once satisfied with local verification results.
* **Release Promotion PRs (`develop` $\rightarrow$ `main`):**
  * Open a PR from `develop` into `main` with release notes and version bumps.
  * Mark the PR **Ready for review** and ensure `skip-ci` is **not** applied so full CI runs per [`docs/ci.md`](ci.md).
  * Once CI passes, merge into `main` via **merge commit**, then tag with `scripts/release.sh tag X.Y.Z` ([`RELEASING.md`](../RELEASING.md)).

---

## 3. Token-Efficiency Guardrails for Agents

1. **Bounded Context:** Never read unrelated crates or entire long documents when a targeted section or `rg` query suffices.
2. **No Duplicate Reads:** Do not re-read files already loaded in the current session unless modified externally.
3. **Compact Outputs:** Keep plans to 3–5 bullets and verification summaries to concise Markdown tables; only print detailed compiler/test traces when diagnosing a failure.
4. **Single-Edit Skill Sync:** Always edit `.agents/skills/<skill>/SKILL.md` first and immediately copy to `.claude/skills/<skill>/SKILL.md` so `./scripts/check-skills-sync.sh` passes on the first try.