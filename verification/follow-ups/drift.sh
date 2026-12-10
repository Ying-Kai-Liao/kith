#!/usr/bin/env bash
# Which code the follow-ups model covers has changed since the model was last confirmed to describe it?
#
#   verification/follow-ups/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated FollowUps.tla / run.sh if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last confirmed to describe the files below (coder/20261210-followups-replace, 2026-12-10, with replace, the run's
# end marking by row id and the owner channel run in a group).
# Not in code at this SYNC: the model's ChannelRoom=TRUE (an owner run in a group carries the room on its token) is
# job 20261210-group-run-room's (M2); here ask_identity in runauth.rs still gives room: None. Re-read when M2 lands.
SYNC=ecc99622edf7b91d63a0719e73992e76d0ba3335

FILES=(
  serve/host/src/followups/            # create (owner token, replace), fire (launch check, powers), sweep (cancel, settle, ended jobs, mark_fired)
  serve/host/src/store/followups.rs    # the rows: fu_mark_set (replace in one transaction), fu_end, fu_reply, fu_set_for_job
  serve/host/src/runauth/followups.rs  # who may create: the owner's token, refused when it names a room
  serve/host/src/detached/sched_launch.rs  # the launch asks the row; the Fired guard marks the row the run fired for
  serve/host/src/run_outbox.rs         # the reply marks the row named in the outbox meta (followUp.id)
  serve/host/src/channels/run.rs       # an owner channel run: owner_channel on its token
  serve/host/src/runauth.rs            # ask_identity: the room an owner run's token carries (ChannelRoom)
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
