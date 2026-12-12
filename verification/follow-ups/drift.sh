#!/usr/bin/env bash
# Which code the follow-ups model covers has changed since the model was last confirmed to describe it?
#
#   verification/follow-ups/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated FollowUps.tla / run.sh if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last confirmed to describe the files below: main 841d5b796 (2026-12-12), read against
# FollowUps.tla when this file was written (the model dates from 2026-12-08, dcee17a0a; the cap and quiet-hour removals and
# the sweep's fired rule since then change no modelled action; checks.tsv, Known gaps, says what is left out).
SYNC=841d5b7963cd1cf2ddc3c7fd6250d90363930094

FILES=(
  serve/host/src/followups/create.rs    # Create (owner only, no room), Put and MarkSet under one lock, the agent's cancel (DropJob, EndRow)
  serve/host/src/followups/source.rs    # ownerReq comes only from what the host sees (app message, tty, owner's routine)
  serve/host/src/followups/sweep.rs     # SweepNoJob, SettleStale, SweepEndedJob, still_valid (LaunchRefuse), end_row's order
  serve/host/src/followups/fire.rs      # the launch's ask before an engine starts (Fire)
  serve/host/src/followups/caps.rs      # the pending window (SETTING_MAX_MS) and the grace the row's expiry uses
  serve/host/src/followups/jobs.rs      # the core's job list, put and drop (jx)
  serve/host/src/followups/mod.rs       # matches(): the job is as the row set it, trigger and task (Match)
  serve/host/src/store/followups.rs     # the row: fu_mark_set, fu_end, fu_set_for_job
  serve/host/src/runauth/followups.rs   # the tool entry: an owner token only, the agent and source from the token
  serve/host/src/detached/sched_launch.rs  # build_with asks fire::at_launch before any engine or log exists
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
