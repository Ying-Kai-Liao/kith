#!/usr/bin/env bash
# Which code the leave model covers has changed since the model was last confirmed to describe it?
#
#   verification/leave/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated PeopleShareLeave.tla / the cfgs if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below (the commit that adds the host half of Leave).
SYNC=eac1e6dfbb347899c3a3e9ec71190b4f339a557e

FILES=(
  serve/host/src/remote/left.rs         # the pull's first step: the left rows, one AUTH_WRITES hold, person found by invite then membership, forget_whole, people_left, the ack
  serve/host/src/remote/cloud.rs        # pull: left::apply before apply_revoked_and_contacts, also while an owner change is held
  serve/host/src/remote/forget.rs       # forget_whole: the one forget a leave and a fresh start share
  serve/host/src/store/left.rs          # people_left, person_of_left, the backstop (has_other_membership)
  serve/host/src/remote/members.rs      # apply_revoked_and_contacts (the un-revoke the forget must precede), end_access (keeps lends: not a leave)
  serve/cloud/src/routes/invites.ts     # leaveComputer (named membership, left marker, open bound invites revoked), the restore guards, acceptInvite single use
  serve/cloud/src/routes/host.ts        # host state: left, the ack
  serve/cloud/src/routes/contacts.ts    # the undo and resume restore guards (left_at IS NULL): no restore brings a leaver back (L3)
  serve/host/src/store/share.rs         # memberships on the Mac: the rows the forget and the backstop read
  serve/host/src/store/suspended.rs     # a pause sets memberships aside here; the backstop counts them (L5)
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
