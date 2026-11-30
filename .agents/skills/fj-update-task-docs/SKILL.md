---
name: fj-update-task-docs
description: Close out a verified Fjord task or workstream leg by updating ROADMAP.md, epic headings, SPEC/RFC references, and deleting CURRENT_TASK.md.
---

# /fj-update-task-docs

Run this step **only after** `/fj-verify`, any required `/fj-security-check`, and version bumps (if applicable) have completed:

1. **Read Metadata:** Read `CURRENT_TASK.md` to get the epic task ID(s), epic file path(s), workstream leg (if in leg mode), and cited spec sections.
2. **Sync Specification (If Behavior Changed):** If the implementation added or modified `fjord.json` fields, MCP tools, or encryption/privacy rules, ensure `SPEC.md` reflects the exact behavior in the same PR. If it added or changed CLI commands, flags, exit codes, or output shapes, update `docs/CLI.md` (the single CLI reference) in the same PR.
3. **Update Canonical Status (`✅`):**
   * In `docs/ROADMAP.md`, mark the completed task row(s) as `✅` and record the bumped version if one was applied.
   * In `docs/epics/<file>.md`, update the matching task heading (`#### ✅ <id> — ...`).
   * If in `leg` mode, append a completion row to the workstream changelog in `docs/workstreams/<file>.md`.
   * If the task advances an RFC in `docs/rfcs/`, update its `Status:` line accordingly.
4. **Keep `AGENTS.md` / `CLAUDE.md` Clean:** Never append task completion logs to `AGENTS.md` or `CLAUDE.md`.
5. **Cleanup Transient State:** Delete `CURRENT_TASK.md` from the repository root (`rm -f CURRENT_TASK.md`).