#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/holder-idle/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated WinKeeper.tla / the cfgs if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was confirmed to describe the files below (re-read 2026-12-11: claims.rs's new fences
# and the rename enqueue refusal are outside the model, see checks.tsv Known gaps).
SYNC=dd3de6c5ca802255de403fdd7880130c93988079

FILES=(
  core/holder/src/holder.rs           # should_idle_out, watch_idle, the ACK arm, drop_core, reap (sweep, then record)
  core/runtime/src/holder_link.rs     # open_claims, step 7 of reconcile, claims::is_reconciled, end_gone: when an unlisted claim ends
  core/runtime/src/conversations/claims.rs     # is_reconciled (once per generation), end_gone's kind filter
  core/runtime/src/conversations/reconcile.rs  # release_unlisted: the effect of ending an unlisted claim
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
