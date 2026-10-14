#!/usr/bin/env bash
# Stop hook: block stopping while there are uncommitted or unpushed changes.
input=$(cat)
# Already blocked once this turn: let Claude stop so a failing push can't loop forever.
[ "$(jq -r '.stop_hook_active // false' <<<"$input")" = "true" ] && exit 0

cd "$CLAUDE_PROJECT_DIR" || exit 0
git rev-parse --is-inside-work-tree >/dev/null 2>&1 || exit 0

dirty=$(git status --porcelain)
ahead=$(git rev-list --count '@{u}..HEAD' 2>/dev/null || echo 0)

if [ -n "$dirty" ] || [ "$ahead" -gt 0 ]; then
  jq -n '{decision: "block", reason: "There are uncommitted or unpushed changes. If tests, review, builds or other subagents are still running, do not commit: say the work is still in progress and stop. Otherwise update PLAN.md if needed, commit with a concise message of a few words, then push."}'
fi
exit 0
