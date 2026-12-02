---
name: fj-task-start
description: Start an explicit Fjord epic task or workstream leg from develop with strict branch naming, minimal context loading, and a compact CURRENT_TASK.md tracker.
---

# /fj-task-start

Execute this skill whenever starting a new task or workstream leg:

1. **Require Explicit Task Target:**
   * Confirm the user provided an explicit task ID (e.g., `1.2`) or workstream leg (e.g., `workstream 0001 leg 1`).
   * If missing or ambiguous, ask which task/leg to run—never guess or auto-pick the next roadmap item.

2. **Sync `develop` & Enforce Branch Governance:**
   * Verify a clean working tree (`git status`).
   * Sync the active integration branch: `git switch develop && git pull`.
   * Never branch off `main` or commit directly to `main` or `develop`.
   * Create a new branch off `develop` using `<type>/<short-kebab-slug>` (lowercase kebab-case) with an approved prefix from `CONTRIBUTING.md` (`feat/`, `fix/`, `docs/`, `chore/`, `refactor/`, `test/`, `ci/`), e.g., `feat/e01-t02-vault-manifest`.

3. **Bounded Context Loading:**
   * Read **only** the assigned task block in `docs/epics/<file>.md` (or `docs/workstreams/<file>.md`) and the exact sections of `SPEC.md` cited by that task.
   * Do not load unrelated crates, epics, or historical docs into context.

4. **Create Transient Tracker (`CURRENT_TASK.md`):**
   * Write `CURRENT_TASK.md` (`<= 100` lines, gitignored) at the repository root containing:
     * `Target:` Epic task ID(s) or workstream leg
     * `Branch:` `<type>/<short-kebab-slug>`
     * `Spec sections:` Cited `SPEC.md` sections
     * `Goal:` 1–2 sentence objective
     * `Deliverables:` Exact files/crates to create or modify
     * `Checklist:` Atomic implementation and verification steps

5. **Output Concise Plan:**
   * Present a 3–5 bullet implementation plan (including planned Conventional Commits `<type>(<scope>): <description>` checkpoints) and begin implementation immediately.
   * Every checkpoint commit also carries a short body saying *why* and what verification ran, and, when agent-assisted, ends with exactly one `Co-Authored-By: <Harness> + <Model> <noreply@<harness-home-domain>>` trailer (`CONTRIBUTING.md` §Body & Co-Authorship).