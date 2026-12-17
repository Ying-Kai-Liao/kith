#!/usr/bin/env bash
# Which code the secret-card model covers has changed since the model was last confirmed to describe it?
#
#   verification/secrets/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated Secrets.tla / run.sh if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last confirmed to describe the files below (re-read 2026-12-10: every change since
# 2026-10-28 is outside the model or an existing action; the rename closer in store/agent_rename.rs is a Known gap).
SYNC=d00476f449e072288fd883a8dc1e2bca4330b9a8

FILES=(
  serve/host/src/cards/secret.rs    # provide, respond, deny, grant, Slot, write_key, open_card, list_keys, revoke_key
  serve/host/src/store/cards.rs     # card_claim, card_claim_release, card_saved, card_answer, cards_sweep, card_withdraw
  serve/host/src/cards/mod.rs       # sweep, answer, delivered, withdraw_entry, withdraw_person (closers of a card)
  serve/host/src/api/cards.rs       # provideSecret, listKeys, revokeKey (owner only)
  serve/host/src/api/bots.rs        # respondPermission: a secret card goes to secret::respond, before any other answer
  serve/host/src/api/roles.rs       # guard: nobody but the owner answers a secret card
  kernel/bin/kith-auth              # set --stdin-json --grant (the Write step), grant, keys, revoke --profile
  core/runtime/src/cards/mod.rs     # the core's card store: claim, release, saved, saved_in, withdraw, sweep, park_run, answer
  core/runtime/src/cards/secret.rs  # the core's secret path: begin, commit (write + save in one transaction), provide, cards.provide
  core/runtime/src/secrets/mod.rs   # the envelope the secret path writes through (put, get, list)
  core/runtime/src/authority/secret_writes.rs  # S-b: the core half of `kith-auth set` on the tombstone (the names, never a value)
  core/api/src/table/cards.rs       # the cards.provide row (owner only, values by the client)
  serve/host/src/store/agent_rename.rs  # rekey_open_rows: a rename withdraws open cards, secret ones too (a Known gap in checks.tsv)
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
