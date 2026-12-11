#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/steps/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated Steps.tla / cfgs if needed, and run.sh --full is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below (the Steps.tla header maps its actions to them).
SYNC=3fc6550692c1c7f9287e13fa55b1156ce829fce7

FILES=(
  core/kernel/src/steps/run.rs        # the pass: lock, kill_overdue on busy, min_gap, grant, record-then-run (spawn_parked, go_and_wait)
  core/kernel/src/steps/serve.rs      # the broker: step_ and call_ tools, the call count, a call's start under the lock and record
  core/kernel/src/steps/status.rs     # run.json (the record a pass kills by) and the last-status rows
  core/kernel/src/lifecycle/proc.rs   # parked_to: the parked child in its own group, the go byte
  core/kernel/src/secrets/exec.rs     # step_grant: the owner and grant test (CheckGrant), then the secret read (ReadSecret)
  serve/host/src/steps.rs             # the host's timer: one pass at a time (TimerPass, flight)
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}"; then
  echo "no covered file differs from $SYNC: the model still describes them"
else
  echo "covered files that differ from $SYNC (read each change; CLAUDE.md, TLA+ models):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
