---
name: fj-create-pr
description: Open a draft GitHub pull request targeting develop (or a release promotion PR into main) following Fjord's branch naming, Conventional Commits v1.0.0, CI rules, and verification checklist.
---

# /fj-create-pr

Run this skill only when explicitly requested by the developer after `/fj-verify`, `/fj-security-check` (if applicable), and `/fj-update-task-docs` have succeeded:

1. **Pre-Flight Checks:**
   * Confirm `CURRENT_TASK.md` has been removed and working tree has no uncommitted changes (`git status`).
   * Confirm the current branch is neither `main` nor `develop`, matches `<type>/<short-kebab-slug>` (`feat/`, `fix/`, `docs/`, `chore/`, `refactor/`, `test/`, `ci/`), and is rebased/up to date with `origin/develop`.
   * Verify all commits on the branch follow [Conventional Commits v1.0.0](https://www.conventionalcommits.org/en/v1.0.0/) (`<type>[optional (<scope>)][optional !]: <description>`, `<= 72` chars), each with a body saying *why* and what verification ran. Because this skill runs as an agent, every commit on the branch is agent-assisted and carries exactly one `Co-Authored-By:` trailer per `CONTRIBUTING.md` §Body & Co-Authorship; human-only branches are exempt from that trailer by the same rule. The PR body ends with `🤖 Generated with <Harness> + <Model>`.
   * Run `./scripts/check-skills-sync.sh` one final time.

2. **Push Branch:**
   * Push the working branch to origin: `git push -u origin HEAD`.

3. **Create Draft Pull Request (`develop` Target):**
   * Always create feature/task PRs as **drafts** targeting `develop` using `gh pr create --draft --base develop` (note: per `docs/ci.md`, PRs targeting `develop` and draft PRs do not trigger CI runners, so the local `/fj-verify` summary in the PR body is the primary quality record):
     * **Title:** `<type>(<scope>): <concise imperative summary>` (Conventional Commits v1.0.0, `<= 72` chars, lowercase, no trailing period).
     * **Body:** Include:
       * Epic task ID(s) / Workstream leg reference (e.g., `Implements 1.2` or `Workstream 0001 Leg 1`).
       * Cited `SPEC.md` sections updated or implemented.
       * Summary of changes (`why` + key crates touched).
       * Local verification checklist results (`fmt`, `clippy`, `workspace test`, `wasm32`, `skills-sync`, and `security-check` if run).

4. **Release Promotion PR (`develop` $\rightarrow$ `main`, Only When Explicitly Requested):**
   * Open against `main` from `develop` (`gh pr create --base main --head develop`).
   * Per `docs/ci.md`, full CI runs only when the `develop -> main` PR is marked **Ready for review** and does **not** carry the `skip-ci` label or `[skip ci]`. Never merge a release PR while `skip-ci` is present.
   * After the merge, the release is tagged with `scripts/release.sh tag X.Y.Z` by a human (see `RELEASING.md`); never create release tags by hand.

5. **Output:** Return the PR URL and wait for explicit human instruction before marking a draft PR ready for review or merging.