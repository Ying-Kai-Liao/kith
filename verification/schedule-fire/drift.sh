#!/usr/bin/env bash
# Which code the model covers has changed since the model was last confirmed to describe it?
#
#   verification/schedule-fire/drift.sh        compares the working tree (so also uncommitted edits) with SYNC
#
# Prints the covered files that differ and a diff stat. No output of changed files = nothing to re-read.
# After you have read the changes, updated Fire.tla / base.consts if needed, and run.sh is as expected,
# set SYNC below to the commit you checked.
set -euo pipefail

# The commit at which the models were confirmed to describe the files below: main dd3de6c5c (2026-12-11 re-sync from
# fa89dc2f5: the unmounted agents folder, the rename refusal at enqueue, the cron turn's timeout and stop_group, read
# against Fire.tla and HostRuns.tla; no action changed, the headers and checks.tsv's Known gaps say what is left out).
# Re-read 2026-12-13 at b4faf65b4: since 7777e06 the runs listing gained startedAt/finishedAt (schedules/call.rs, a read of the
# turn's own times: Fire.tla does not describe the listing) and the host's own routine run names its turn `schedule` at enqueue
# (writer_turn.rs source_of; it is keyed, so hostclaim.queued never lists it, and it has no fire row, so the pause fence does not
# read it): no step of Fire.tla or HostRuns.tla changed. Models unchanged; run.sh: every row as expected.
# Re-checked 2026-12-24 at c9fb6ae5c: a person's job is checked against their share at save and at fire, and taking the right
# away stops its turns. Fire.tla gained the switch, the share number, the skip in the fire step and the stop in the authority
# step (variants share, share-no-*). The claim belt and the stop of a run's helpers are not modelled (checks.tsv Known gaps).
# run.sh: every row as expected.
SYNC=c9fb6ae5ca3ecfc16edc6298b6cadc0f96daeff4

FILES=(
  core/runtime/src/conversations/warm.rs  # adopt: the host's claims after a host restart (HostAdopt; package C changes it)
  core/runtime/src/hostclaim.rs  # hostclaim.queued, redeemedBefore (the runner's cancel of a redeemed turn)
  core/runtime/src/import/schedules.rs  # import of the schedule files into the index
  core/runtime/src/cutover/modules/schedules.rs  # the schedules cutover module
  core/runtime/src/cutover/modules/schedules_back.rs  # the rollback's hand-back (H4): next runs, state.json last
  core/runtime/src/cutover/modules/schedules_back_tests.rs  # its cases
  core/runtime/src/cutover/modules/schedules_switch.rs  # the step: host.lock, tick.lock (H1), the import (H2 anchor, H3 live run)
  core/runtime/src/cutover/modules/schedules_gate.rs  # gate conditions; condition 6 (package F) is Handover.tla's OldWait
  serve/host/src/agent/bot/writer_turn.rs  # HostRuns SeeDied: End::Died cancels a bot turn
  core/procstart  # the start stamps condition 6's lister of old ticks matches on (OldWait)
  kernel/bin/kith-sched               # tick(): the catch-up window, the paused skip, the "still running" skip (the rule M4-3 replaces)
  core/runtime/src/schedules          # M4-2 store and index; M4-3 tick, fire (the one transaction), run now, the webhook entry
  core/runtime/src/migrations/schedules  # sched_tick, sched_fires, sched_runs (unique keys)
  core/runtime/src/conversations/claims.rs  # enqueue_turn, claim, park, unpark_ready, expire_parked, revoke_person
  core/runtime/src/conversations/reconcile.rs  # Restart: step 5 (rule K keeps the host's live claims)
  serve/host/src/detached/core_runs.rs  # who runs a fired turn: the host's runner (hostclaim.queued, cancel a redeemed one)
  serve/host/src/detached/core_cron.rs  # a cron job's turn: claim it, start `kith-sched run-turn` detached, report its end (package C)
  serve/host/src/detached/run_door.rs  # the detached run's waiter: the deadline, stop_group (TERM, KILL, wait until the group is gone), the report (HostRuns row 4)
  core/runtime/src/conversations/sched_run.rs  # the cron run's claim: claim_run, attach (the check-and-set), paused_in (package C)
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
