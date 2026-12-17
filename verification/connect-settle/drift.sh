#!/usr/bin/env bash
# Which code the connect-card model covers has changed since the model was last confirmed to describe it?
#
#   verification/connect-settle/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated ConnectSettle.tla / run.sh if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last confirmed to describe the files below. Written by architect 2026-12-18 as a
# design model before cards/connect.rs existed; confirmed against the code by the connect-card host PR (2026-12-18): the
# settle in cards/connect/settle.rs follows the rules in ConnectSettle.tla's header, and run.sh is as expected.
SYNC=352ea4c4e423dddca3771863c43b705660cdf2d3

FILES=(
  serve/host/src/cards/connect.rs   # the connect card: request, plan, respond (Not now), connectStart/Check, the sweep and start recovery
  serve/host/src/cards/connect/     # settle.rs (claim, g0, granting, pre/post check, take-back, recover), ports.rs (the reads and the grant)
  serve/host/src/cards/mod.rs       # sweep (expiry), start (recovery of a claimed connect card), close_entry, withdraw closers
  serve/host/src/store/cards.rs     # card_claim, card_saved, card_withdraw, cards_sweep (skips a row marked granting)
  serve/host/src/store/connect_cards.rs  # the card's own row: connect_claim (g0), connect_release, connect_granting, connect_done
  serve/host/src/store/agent_rename.rs  # rekey_open_rows: a rename's withdraw skips a row marked granting
  serve/host/src/api/bots.rs        # respondPermission: a connect card's Not now / old-app Give access
  serve/host/src/market/removal.rs  # mark_owed (bumps the app's generation), owed, generation, release_all, settle, clear_owed, remove_composio
  serve/host/src/market/composio.rs # connect (the pending account id), connection (its status), disconnect
  serve/host/src/market/oauth.rs    # finish_for_cards: the native sign-in's settle trigger
  serve/host/src/market/mod.rs      # update_connectors and store.connector_lock: the lock the checks run under
  serve/host/src/api/marketplace.rs # composioConnect/Disconnect, removeConnector, connectorSignInFinish, connectStart/Fields/Check
  serve/host/src/api/http.rs        # /oauth/callback: the desktop loopback finish, the native sign-in's other trigger
  serve/host/src/api/kith_tools.rs  # connect: the grant (`kith <agent> connect`)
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
