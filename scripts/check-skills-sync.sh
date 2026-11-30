#!/usr/bin/env bash
set -euo pipefailAGENTS_DIR=".agents/skills"
CLAUDE_DIR=".claude/skills"if [ ! -d "$AGENTS_DIR" ] \vert{}\vert{} [ ! -d "$CLAUDE_DIR" ]; then
echo "ERROR: Both $AGENTS_DIR and$CLAUDE_DIR must exist." >&2
exit 1
fidiff -rq "$AGENTS_DIR" "$CLAUDE_DIR"
echo "OK: .agents/skills and .claude/skills are byte-identical."
