#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/guest-accounts/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated GuestAccounts.tla / the cfgs if needed, and run.sh is as expected,
# set SYNC below to the commit you checked (and in .claude/skills/guest-accounts/SKILL.md).
set -euo pipefail

# The commit at which the model was confirmed to describe the files below (origin/main when the model was added; the design is docs/plans/guest-own-connectors.md).
SYNC=1ec393347c98deda00704d95bcb59a390252ead0

FILES=(
  core/kernel/src/secrets/grants.rs   # granted: the agent@person row, no fallback for a guest
  core/kernel/src/secrets/mcp.rs      # wanted
  core/kernel/src/launch/mcp.rs       # merged
  core/kernel/src/launch/plan.rs      # the guest branch of mcp_config
  serve/host/src/market/access.rs     # decide: the host's per-call check
  serve/host/src/market/composio.rs   # per-person user ids, composioCall's use of the held profile
  serve/host/src/market/composio/guest.rs  # the guest slot, read-only config, guest call
  serve/host/src/market/own_accounts.rs    # finish, disconnect and the closing sweep
  core/runtime/src/authority/revoke.rs  # remove/leave delete a guest's own profiles
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}"; then
  echo "no covered file differs from $SYNC: the model still describes them"
else
  echo "covered files that differ from $SYNC (read each change; see the skill, 'When you change covered code'):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
