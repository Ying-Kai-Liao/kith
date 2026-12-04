---
name: revoke-access
description: TLA+ model that a revoked person and their bots reach nothing on any of the owner's Macs - no turn, helper, delivery, bridge message or guest door - from the moment the cloud has the revoke, and that undo restores exactly what they had. Covered code is listed in verification/revoke/drift.sh. Use to answer "can a revoked person still get in, through any door or Mac?".
---

# Revoke access: a revoked person reaches nothing, anywhere

A revoke is one fact, a `revoked` state on the person, that must win over every row on every Mac, put their bots to
sleep and stop a running turn from reaching them. Undo must give back exactly what they had. The failures need two
Macs and a lost cloud link at the right moment, so the order of steps is checked by the model
(`verification/revoke/RevokeDoors.tla`, plus `Reconcile.tla` and `ReconcileOwed.tla`); tests check each step. Run
`verification/revoke/run.sh` (CI runs it in shards; `--shard-check` must pass after adding rows). `checks.tsv`,
`reconcile.tsv` and `reconcile-owed.tsv` say which rows must pass and which must fail.

## What is promised, and the harm if not

- `R1`, `R2`: once the revoke is on a Mac, no turn starts there for the person or their bot, through any door; the
  revoked state beats every row, `*` included. Harm: agents shared with everyone stay open to them.
- `R4`: revoke and undo never touch rows; after undo the person has exactly what they had.
- `R5`, `R5c`: a running turn delivers nothing and spawns no helper once the revoke is on that Mac, and from the
  moment the cloud has it on every Mac.
- `R6`, `R6c`, `R6cDown`, `R6cWake`: no Mac starts a turn for them until undo, also while a Mac cannot reach the cloud
  and for messages Telegram queued while it slept.
- `BotBelowOwner`, `BotDoorCut`: a bot is never allowed, nor runs a door, where its owner is not.
- `DoorD1`, `DoorD2`, `DoorD2c`, `DoorsCutWithRevoke`, `DoorNoResurrect`: no guest door starts for a revoked person,
  a running one is stopped, and undo never revives a swept door.
- `RetryKeepsRestored`: a retried revoke sweep after an undo ends nothing the undo restored.

## Rules the model relies on

- `may()` checks the person's `revoked` flag before any row. Bots are cut through their owner's `may()`. The owner
  is never revoked: revoke refuses the owner, and a revoked person is never promoted to owner.
- Revoke and undo go to the cloud first, then apply locally. When the cloud cannot be reached, a terminal revoke or
  undo is refused, never applied locally only. An offline local revoke breaks `R6`.
- Each Mac applies the cloud's revoked list before memberships in `pull`.
- Every door re-checks access at the act (turn start in the channels' queue, the answer, each outbox flush, each
  helper spawn, each bot ask), not only at intake. Every non-owner check waits while the Mac is out of sync
  (`held`), then refuses. A helper that reads only `may()` breaks `R5c`.
- A guest door's access check, claim and start are one step under one lock. Splitting them breaks `DoorD2`.
- In the core, a revoke marks the person's and their bots' door rows swept and withdraws their cards in the same
  transaction as the suspend. Undo leaves swept rows swept.
- The core's revoke order: bump the epoch and sweep claims, then end the ask tree. Each step is idempotent and a
  crash is replayed from the open-removals record.
- The core commits a revoked person's claims to `ending`; the daemon's kill re-send pass signals them, so a lost host
  signal is not final. The re-send must not depend on the holder link.
- Every host narrowing acts on every id the person is held under (`held_under`), not only the current id. If the ids
  cannot be read, cut by the given id and record an owed cut; every undo clears it.
- A new door that starts a turn or delivers is a new model action.

## Open findings (rows that fail on purpose)

- `rename-undo-miss`: an undo whose read of the ids fell back to the current one leaves the old id set aside. Fails
  closed; the owner undoes again.
- `core-only-write` `R1`: unswitched, a hand-run core-call that writes the revoked fact leaves the host's gate open
  for up to one gate interval. No production writer does this.
- `switched-router-door`, `switched-core-door` `BoxD2`: on a switched Mac a revoke can land between the door's row
  and its box start; the revoke's sweep bounds it.
- `door`, `bot-door` `DoorsCutWithRevoke`: without the core's door hook the sweep comes later than the revoke.
- `RetryKeepsRestored` in code: an owed sweep is dropped only if the person was suspended in the host store. A revoke
  that left nothing to suspend is retried after an undo and ends the restored runs once. Fails safe; fix by judging
  the authority's revoked state.

## Not covered

- The sync lease: the model reads the cloud atomically. A Mac whose link died silently, or whose serve crashed, keeps
  serving for up to `LEASE` (120 s) while a revoke cannot reach it.
- The gap between a launch's in-sync read and its claim against a revoke not yet pulled.
- A person known only by a bridge handle (no Kith account) is revoked on that Mac only.
- Paired computers: `peerAsk` (`serve/host/src/remote/peer_asks`) now starts runs but has no model action, and the
  peer files and `core/runtime/src/kill_resend.rs` are not in drift.sh.
- Time, more than two Macs, one person and one bot, revoke and undo at most once. While serve is down nothing sweeps
  running doors.

## Tests of each step

`kernel/tests/kith-auth-revoke-check`, `kernel/tests/kith-auth-props.py`, the host's `revoke_tests`,
`kernel/tests/kith-guest-helper-check`, `kernel/tests/kith-guest-door-check`, `serve/cloud/test/invites.test.ts`,
`core/runtime/src/authority/tests/revoke.rs`.
