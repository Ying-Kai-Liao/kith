#!/usr/bin/env bash
# Which code the rooms models cover has changed since the models were last confirmed to describe it?
#
#   verification/rooms/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated the .tla / variants if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# Only RoomSeat.tla was confirmed to describe its files at this commit (its review fix, PR #1902, 2026-12-09). For
# Rooms2, Rooms3, RoomJobs and RoomsRename (written 2026-11-12 to 11-16) and RoomGrants (12-01) it is an unreviewed
# baseline: they had no SYNC before this file, so drift is reported from here on only.
SYNC=e906de1d1bee61ee542b072089935b3b68825f7b

FILES=(
  serve/host/src/chat/room_turn.rs      # Rooms2: what a room turn reads and stamps
  serve/host/src/chat/room_input.rs     # Rooms2: the input cut at a leave, the trigger check
  serve/host/src/chat/group.rs          # Rooms2: steer, warm reuse across a join
  serve/host/src/hub/room_turns.rs      # Rooms2: the room turn queue
  serve/host/src/agent/bot/room_turn.rs # Rooms2: a bot's room turn
  serve/host/src/agent/hq.rs            # Rooms3: a door a turn runs carries the turn's start gen (ROOM_GEN_ENV)
  serve/host/src/runauth/room.rs        # Rooms2/RoomJobs: the room run's basis
  core/runtime/src/runs.rs              # RoomJobs: a room person's token, the basis rules, a member's revoke
  core/runtime/src/runtools.rs          # RoomJobs: the room door's tool run
  core/runtime/src/call.rs              # RoomJobs: the call path a room run takes
  core/kernel/src/launch/room.rs        # RoomJobs: the launch narrows by the basis
  core/kernel/src/access/rules/room.rs  # RoomGrants: resolve_room, the answer for a person not given the agent
  core/runtime/src/authority/rooms.rs   # RoomGrants: room grants and agent_groups, kept under the first id
  serve/host/src/chat/room_people.rs    # RoomsRename: a join, a removal and a leave over every id held_under returns
  serve/host/src/store/room_people.rs   # RoomsRename: one stay per person
  serve/host/src/remote/core_revokes.rs # RoomsRename: a revoke under every id
  serve/host/src/chat/room_access.rs    # RoomSeat: live_seat, seat_now, the record of what the core allowed (SEEN, epoch)
  serve/host/src/chat/room_post.rs      # RoomSeat: a post's seat check
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}"; then
  echo "no covered file differs from $SYNC: the models still describe them"
else
  echo "covered files that differ from $SYNC (read each change; CLAUDE.md, TLA+ models):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
