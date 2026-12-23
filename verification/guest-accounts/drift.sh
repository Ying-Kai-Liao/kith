#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/guest-accounts/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated GuestAccounts.tla / the cfgs if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below (the design is docs/plans/guest-own-connectors.md):
# flow/guest-ios-journey-drive-signin, 2026-12-23. A new sign-in now replaces the older account: the model's MoveGrant,
# then DropOld (own_accounts.rs replace_older), with NoAccessLost and the broken row brk-replace-drop; MaxMine = 1 keeps
# design-ren2 as it was. Not modelled: which of the two is kept when the newer one does not work (no account expires
# here), and the remembered failed sign-in (it grants nothing).
# Re-read after merging main (ab7b3d6d1, model unchanged): the check before a Use (ready_for_use) is only stricter than
# RequestGrant and takes an account RequestGrant may take; the guests' service file, `guestOnly` owner runs, the guest
# tool and web fences and the apps' resync events are not modelled and write no row.
SYNC=ab7b3d6d17752af40abfdbc03ee448b1d8c47410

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
  core/runtime/src/authority/own_accounts.rs  # the own-account writes, close_all_of
  core/runtime/src/authority/write.rs   # forget, member --rm by the current id
  core/runtime/src/authority/agents.rs  # the rename merge keeps G5 (settle_merged)
  serve/host/src/remote/forget.rs       # forget_whole: the End first, then the host's rows, the core's removal last
  serve/host/src/store/share.rs         # forget_person_rows, ended_people
  serve/host/src/remote/members.rs      # end_access: the last membership gone ends their accounts
  serve/host/src/api/people.rs          # revoke_person: a Remove ends their accounts
  kernel/bin/kith-auth                  # exec's core read at start (AccountGrants s2a), set, revoke of the agent@person row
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
