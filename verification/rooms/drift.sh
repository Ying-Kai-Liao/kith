#!/usr/bin/env bash
# Which code the rooms models cover has changed since the models were last confirmed to describe it?
#
#   verification/rooms/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated the .tla / variants if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# Only RoomSeat.tla was confirmed to describe its files at cb39ff3f3 (its review fix, PR #1902, 2026-12-09). For
# Rooms2, Rooms3, RoomJobs and RoomsRename (written 2026-11-12 to 11-16) and RoomGrants (12-01) it is an unreviewed
# baseline: they had no SYNC before this file, so drift is reported from here on only.
# Moved 2026-12-14 to origin/main at #2020 with RoomBind.tla (which names a room's conversation, the session it is bound to and the
# session a turn prompts; its files join the list below, written against this commit). The one covered file that had changed since
# cb39ff3f3, serve/host/src/agent/hq.rs, changed for the owner lanes' kithpermit entry and run_network (Launch.run_network,
# with_claude_permit_server): no door, gen or room rule; the rooms models are unchanged by it.
# Moved 2026-12-14 to the commit of room-turn step 3b (the core binds the session: rows::bind, hostclaim.turn's rebind and have,
# hostclaim.ensure answering the epoch's conversation, a new conversation named by another's session refused), which RoomBind.tla
# already described (its bind-design rows; BeginToday is the older host that sends no rebind). The covered files that changed since
# the last SYNC: claims.rs (the reaper of #2020: it ends a running host turn claim whose process is gone, no bind or room rule) and
# the four files of 3b.
# Moved 2026-12-14 to the commit of room-turn step 3c (the host: a room actor keeps the epoch's conversation from hostclaim.ensure,
# Turn.rebind is sent on every claim, hostclaim.turn's `session` refusal is Begin::Have and the writer_claim loop loads `have` or
# rebinds a session the process made, a pulled schedule's fire rebinds), which RoomBind.tla already described (BeginDesign, Ensure,
# Reload, the have and mixed branches; its host may rebind on any turn, the code's only for a session it made or a fire). The
# covered files that changed since the last SYNC: writer_turn.rs and core_writer.rs (this step); no other covered file.
# Moved 2026-12-23 to the commit that adds KITH_ROOM_AUTHOR=* (group routines, R1): launch/room.rs grant_in with Asked::Nobody, every
# seat another's turn and no cap read. RoomGrants.tla now has the Nobody author, the NobodyNarrows property and the
# grants-nobodyowner row (a scheduled run launched as Kai: expected fail); the grants-design and grants-code* rows still pass. The
# other covered files changed since 90b2fcd6c (other PRs); skimmed for this model only:
# read: room project sharing (room_projects, KITH_ROOM_FILES), a person's files in a room (room_post.rs), the leave's cards and
# project cut (room_people.rs), a revoke's cut, and the New session rebinds (writer_turn.rs, core_writer.rs): none of them reads
# an author, a grant or a seat's level, so RoomGrants is unchanged by them; RoomBind's rows are not re-read here (model unchanged: RoomBind).
# Moved 2026-12-24 to the second core PR (hostclaim.turn's `replaces`: a rebind is a compare-and-set in the claim's transaction; a wake
# turn binds nothing; held_elsewhere ignores old `acp:` wake rows), which RoomBind.tla now describes (Replaces, OtherLane, Wake; rows
# bind-design-cas, bind-broken-overwrite, bind-broken-wake). The covered files that changed: hostclaim.rs, failover.rs, rows.rs.
# Moved 2026-12-24 to the merge of origin/main into that PR (both notes above). run.sh: every row as expected on the merged tree.
# RoomBind and main's side (writer_turn.rs, group.rs, room_post.rs, room_input.rs): the claim, `rebind` and the bind are
# unchanged; a backup account's thread turn that gives its claim up for a terminal is the Fail action; a member's stop only ends
# turns. RoomGrants and this branch's side (hostclaim.rs, failover.rs, rows.rs): none reads an author, a grant or a seat's level.
# Rooms2, RoomSeat, RoomsRename and main's room member controls (skimmed for them): a thread reply is a post under the same
# seat check and reading rules, stop / unsend / mark read add no read of the room and no seat rule, and the read marker is
# not modelled; they are unchanged.
SYNC=da04f8520e453a5519e3190809e1cb7181ebb7b8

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
  serve/host/src/agent/bot/writer_turn.rs # RoomBind: a room turn's conversation (epoch_conversation: hostclaim.ensure's answer, kept), the session it prompts (OwnedTurn.session), rebind, follow_core (Begin::Have), reload_under_claim, begin_again
  serve/host/src/terminal/core_writer.rs # RoomBind: ensure_room, attempt / claim_turn: hostclaim.enqueue, then hostclaim.turn with the conversation, the session (lock_key) and rebind; not_claimed: Begin::Have
  core/runtime/src/hostclaim.rs         # RoomBind: ensure (a room's conversation), turn (claim_next with the session to prompt and rebind), enqueue (a new conversation named by another's session is refused)
  core/runtime/src/conversations/basis.rs # RoomBind: check_target, create_room_conversation, ensure_room (R-g: one conversation per agent, room and join epoch)
  core/runtime/src/conversations/claims.rs # RoomBind: claim_checked_in (the claim the session row is written in)
  core/runtime/src/accounts/failover.rs # RoomBind: claim_next (the claim and transcripts::rows::bind in one transaction)
  core/runtime/src/transcripts/rows.rs  # RoomBind: bind (a conversation's session row: insert, same, refuse with have, rebind to a session no row holds); start (an older host: the row that is there is kept)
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
