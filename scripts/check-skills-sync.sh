#!/usr/bin/env bash
set -euo pipefail

AGENTS_DIR=".agents/skills"
CLAUDE_DIR=".claude/skills"

if [ ! -d "$AGENTS_DIR" ] || [ ! -d "$CLAUDE_DIR" ]; then
  echo "ERROR: Both $AGENTS_DIR and $CLAUDE_DIR must exist." >&2
  exit 1
fi

diff -rq "$AGENTS_DIR" "$CLAUDE_DIR"
echo "OK: .agents/skills and .claude/skills are byte-identical."
