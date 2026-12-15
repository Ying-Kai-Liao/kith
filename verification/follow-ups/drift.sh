#!/usr/bin/env bash
# Which code the follow-ups model covers has changed since the model was last confirmed to describe it?
#
#   verification/follow-ups/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated FollowUps.tla / run.sh if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last confirmed to describe the files below (coder/20261211-schedule-last-fire, 2026-12-11:
# replace, the run's end marking by row id, the sweep counting only a run of the row's own time whose turn is done). What it
# leaves out is under Known gaps in checks.tsv. Re-read for PR #1916: an owner run on a group thread carries the room.
SYNC=ecb6670728c645e3a39bd42474b509235693e0ae

FILES=(
  serve/host/src/followups/            # create (owner token, replace), fire (launch check, powers), sweep (cancel, settle, ended jobs, mark_fired)
  serve/host/src/store/followups.rs    # the rows: fu_mark_set (replace in one transaction), fu_end, fu_reply, fu_set_for_job
  serve/host/src/runauth/followups.rs  # who may create: the owner's token, refused when it names a room
  serve/host/src/detached/sched_launch.rs  # the launch asks the row; the Fired guard marks the row the run fired for
  serve/host/src/run_outbox.rs         # the reply marks the row named in the outbox meta (followUp.id)
  serve/host/src/channels/run.rs       # an owner channel run: owner_channel on its token
  serve/host/src/runauth.rs            # owner_env_identity, owner_group_room: the room an owner run's token carries (ChannelRoom)
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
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
