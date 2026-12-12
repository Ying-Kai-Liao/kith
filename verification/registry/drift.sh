#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/registry/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# With a difference it prints the covered files that differ from SYNC, a diff stat, untracked covered files and the commits
# touching them since, and exits 1. With none it prints one line saying the model still describes them and exits 0.
# Exit 2: SYNC is not in this clone.
# After you have read the changes, updated RegistryStep.tla / base.consts if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the model was last read against the code below: main after #1922 (re-read 2026-12-11: the Rust hook
# threads/spool.rs, the rename mover, the re-read's tombstone note). P1 (#1040) is the core side, P2 (#1041) the Python side.
SYNC=dd3de6c5ca802255de403fdd7880130c93988079

FILES=(
  kernel/bin/kith-sessions                        # record(): the hook, Files mode and Writer mode (spool, call, delete own)
  kernel/lib/kith_registry.py                     # switched, order_key, valid, lock_at, spool, call, drain, sweep_temps (P2)
  kernel/bin/kith-sched                           # prune_terminal: skip in Writer mode, the Files-mode inbox drain
  core/runtime/src/transcripts                    # session.record (txn, per-sid file write), reconcile, drain, prune (P1)
  core/runtime/src/import/transcripts.rs          # import from files into rows
  core/runtime/src/cutover/modules/transcripts*.rs # the step: preflight, answer (same_answer, re-read), back (cancel, export_back), the module
  core/runtime/src/daemon.rs                      # the session.record dispatch, the 60 s reconcile + drain
  core/kernel/src/threads/registry.rs             # the Rust port of record: build, the Files-mode write under the sid lock
  core/kernel/src/threads/spool.rs                # the Rust hook (bin/kith runs it once threads is switched): both modes, drain
  core/kernel/src/threads/core.rs                 # registry_switched: marker or switch file, the hook's mode
  core/runtime/src/authority/agent_move_registry.rs # kith rename: rewrites a row and file of the old agent under the sid lock
)
paths=()
for f in "${FILES[@]}"; do paths+=("${f%% *}"); done

root=$(git rev-parse --show-toplevel)
cd "$root"
git cat-file -e "$SYNC^{commit}" 2>/dev/null || { echo "drift.sh: $SYNC is not in this clone; git fetch origin" >&2; exit 2; }
if git diff --quiet "$SYNC" -- "${paths[@]}" && [[ -z $(git ls-files --others --exclude-standard -- "${paths[@]}") ]]; then
  echo "no covered file differs from $SYNC: the model still describes them"
else
  echo "covered files that differ from $SYNC (read each change; CLAUDE.md, TLA+ models):"
  git diff --stat "$SYNC" -- "${paths[@]}"
  git ls-files --others --exclude-standard -- "${paths[@]}" | sed 's/^/ new, untracked: /'
  echo
  echo "commits touching them since:"
  git log --oneline "$SYNC"..HEAD -- "${paths[@]}" || true
  exit 1
fi
