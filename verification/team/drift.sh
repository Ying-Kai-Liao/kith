#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/team/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated Team.tla / the cfgs if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below: origin/main when the model landed (2026-12-08),
# before serve/host/src/team/ existed. The first re-sync is the read of that code against the model.
SYNC=7d0161aac9ab9c2b65e6fedd7257b64047f066ee

FILES=(
  serve/host/src/team/                # the goal row, hand, the sweep (read, commit, rekick), delivery, done, Stop/drop
  serve/host/src/store/team.rs        # the rows: the compare-and-set commit of a wake and of stuck, the lead's last turn start, pause
  serve/host/src/agent/bot/team.rs    # the lead's turn start: what the goal thread holds is seen (the rekick's "seen")
  serve/host/src/chat/room_people.rs  # a person joining or leaving pokes the sweep, whose next pass pauses or opens the room's goals
  serve/host/src/agent/bot/hq.rs      # the team token a lead's turn carries (kith team ...)
  serve/host/src/chat/group.rs        # the goal-thread responders: the lead's lane, the in-memory kick, a Kai line queues a kick
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}"; then
  echo "no covered file differs from $SYNC: the model still describes them"
else
  echo "covered files that differ from $SYNC (read each change; see the skill, 'Update the model'):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
