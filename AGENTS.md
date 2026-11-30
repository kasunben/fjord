# AGENTS.md — Fjord Operating Rules for AI Coding Agents

This file defines mandatory operating rules, architectural invariants, Git/commit conventions, and token-efficiency guardrails for AI coding agents (**Claude Code, Codex, Antigravity, OpenCode, and Open WebUI**) working in **Fjord**.

* **Architecture & Schemas:** [`SPEC.md`](SPEC.md)
* **Development Lifecycle:** [`docs/development-workflow.md`](docs/development-workflow.md)
* **Branching, Commits & PR Policy:** [`CONTRIBUTING.md`](CONTRIBUTING.md)
* **CI Trigger & Release Gate Rules:** [`docs/ci.md`](docs/ci.md)

---

## 1. Repository & Branch Governance

| Branch | Rules for Agents |
| :--- | :--- |
| `main` | **Protected release branch.** NEVER commit directly to `main`, push to `main`, or open a feature PR targeting `main`. |
| `develop` | **Permanent active integration branch.** Always sync `develop` before starting a task (`git switch develop && git pull`). Never delete or force-push `develop`. |

### Branch Naming (`<type>/<short-kebab-slug>`)
All working branches cut from `develop` MUST use lowercase kebab-case with an approved prefix:
* `feat/<slug>` — new features, crates, CLI commands, or MCP tools
* `fix/<slug>` — bug fixes, security patches, or privacy regressions
* `docs/<slug>` — documentation, `SPEC.md`, RFCs, ADRs, or skill definitions
* `chore/<slug>` — dependencies, tooling, scripts, or repo housekeeping
* `refactor/<slug>` — internal restructuring with no behavior change
* `test/<slug>` — test suites, fixtures, or integration harnesses
* `ci/<slug>` — GitHub Actions workflow or release gate updates

### Commit Messages (Conventional Commits v1.0.0)
Every commit and PR title MUST follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):
* **Format:** `<type>[optional (<scope>)][optional !]: <description>` (`<= 72` chars, imperative mood, lowercase description, no trailing period).
* **Allowed Types:** `feat`, `fix`, `docs`, `chore`, `refactor`, `test`, `ci`, `perf`, `build`, `style`, `revert`.
* **Recommended Scopes:** `core`, `git`, `index`, `mcp`, `backup`, `cli`, `wasm`, `crypto`, `privacy`, `skills`, `ci`, `docs`.
* **Breaking Changes:** Append `!` before `:` (e.g., `feat(mcp)!: enforce signed capability tokens`) and include a `BREAKING CHANGE:` footer.

### CI Awareness
Per [`docs/ci.md`](docs/ci.md), GitHub Actions CI runs **only** on `main` commits and **non-draft** `develop` $\rightarrow$ `main` PRs without `skip-ci`. Because feature branches and `develop` trigger **zero** remote CI jobs, agents MUST run full local verification (`/fj-verify`) before pushing or opening a draft PR.

---

## 2. Hard Architectural & Security Invariants

1. **WASM Purity in `fjord-core`:**
   * `crates/fjord-core` MUST compile cleanly for `wasm32-unknown-unknown` (`cargo check --target wasm32-unknown-unknown -p fjord-core`).
   * Never introduce OS filesystem (`std::fs`), network sockets, threads, or process spawning inside `fjord-core`.
2. **Zero Plaintext Leaves Trusted Devices:**
   * With vault encryption on, Git objects, remotes, backups, logs, and temp files (`/tmp`) MUST contain only ciphertext. Plaintext is allowed only in memory and in the owner's local working tree (`SPEC.md` §7.1).
   * All key material and decrypted buffers MUST be wrapped in `zeroize::Zeroizing<T>`.
3. **Server-Enforced MCP Scopes (`fjord-mcp`):**
   * A client's preset and scope (`owner`, `curator`, `capture`, `assistant`, `reader`) MUST be resolved exclusively from authenticated transport, OAuth grant, or token configuration—never from tool arguments, prompts, or unauthenticated headers. Default deny.
   * Notes above a client's `max_sensitivity` MUST be invisible (reported as `not_found`, never affecting search results or counts), and redacting presets MUST pass responses through `fjord-core` privacy redaction **before** JSON serialization (`SPEC.md` §8).
4. **No Secret or PII Logging:**
   * `tracing` macros (`info!`, `debug!`, `warn!`, `error!`) MUST never emit decrypted note bodies, user queries containing PII, Bearer tokens, or private keys.
5. **Safe External Process Spawning (`fjord-git`, `fjord-backup`):**
   * External binaries (`git`, `rclone`) MUST receive arguments via structured `std::process::Command::args` arrays—never via shell string interpolation (`sh -c`).

---

## 3. Token-Efficiency & Execution Rules

1. **Require Explicit Task Target:** Read `CURRENT_TASK.md` first when present; if absent, ask the developer which task ID or workstream leg to run via the `/fj-task-start` skill. Never guess or auto-pick the next roadmap item. Start work only when given an explicit task ID (e.g., `1.2`) or workstream leg.
2. **Minimal Context Loading:** Read only the assigned task block in `docs/epics/`, the cited sections of `SPEC.md`, and the 2–5 source files directly relevant to the change. Prefer targeted `rg` symbol lookups over full-file dumps.
3. **Transient Task Tracking (`CURRENT_TASK.md`):** Create `CURRENT_TASK.md` (`<= 100` lines, gitignored) during `/fj-task-start` and delete it (`rm -f CURRENT_TASK.md`) during `/fj-update-task-docs` before opening a PR.
4. **Compact Outputs:** Keep implementation plans to 3–5 bullets and verification results to a compact Markdown Pass/Fail table. Only include raw compiler/test output when diagnosing a failure.
5. **Mirrored Agent Skills Parity:**
   * Canonical skill files live in `.agents/skills/<skill-name>/SKILL.md` and MUST be mirrored byte-for-byte in `.claude/skills/<skill-name>/SKILL.md`.
   * Whenever a skill file is created or edited, copy it immediately and verify with `./scripts/check-skills-sync.sh`.
   * Never append task completion logs to `AGENTS.md` or `CLAUDE.md`.
6. **Draft PRs First:** Always create feature/leg PRs as **drafts** targeting `develop` (`gh pr create --draft --base develop`) and wait for explicit human instruction before marking ready for review.