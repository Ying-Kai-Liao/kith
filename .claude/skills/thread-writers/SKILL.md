---
name: thread-writers
description: TLA+ model that one thread (one Claude session) has one writer at a time - terminal runs and --resume, app sends and host turns, bot guest asks, take-overs, and the core-writer claim rows plus the stub's lock. Covered code is listed in verification/threads/drift.sh. Use to answer "can two things write to this conversation?" or when a new path starts Claude on a thread's session.
---

# Thread writers: one writer per thread

A thread is one Claude session. A terminal run (or `--resume`, or a one-shot), an app `send`, the host's queue and
a bot guest's `botAsk` can all write to it; a wake only starts one of these. Two writers on one session fork or
corrupt the conversation. That is a question of step order, so it is checked by the model
(`verification/threads/Threads.tla`), not by tests. Run `verification/threads/run.sh` (and `--slow` for
`checks-slow.tsv`); `checks.tsv` says which rows must pass and which must fail.

## What is promised, and the harm if not

- `OneWriter`: at most one live terminal or prompted host turn (core writer: one live engine process) holds the
  thread. Harm: two Claude processes on one session.
- `TakeoverOnlyWhenIdle`, `NoForeignSignal`: a take-over never SIGTERMs a busy terminal or a reused pid.
- `ResumeRefused*`, `SendRefusedWhenHostSeesTerminal`, `BotRefusedWhileHeld`: each entry point refuses while another
  writer holds the thread.
- `ContinuesLastSession`, `CacheNeverStale`: a host turn starts on the session the last writer left, never on a
  cached one the terminal has written since. Harm: the agent answers without seeing what the terminal did.
- Core writer: `ClaimOutlivesEngine` (a claim ends only after its process is gone), `LockCoversRunning`,
  `TerminalCovered`, `ClaimsExclusive`, `NoBeginWhileHeld`, `NoLeakedClaim`.
- The `Never*` rows must fail: they prove the runs reach each kind of turn, so a pass is not vacuous.

## Rules the model relies on

- One step in code is one action. A check followed later by its act is two actions, because another writer can act
  between them. Do not merge a check into its act in the model unless the code holds a lock across both.
- Every Claude start takes the claim before claude starts. `resolve` claims before it asks the host.
- Takers serialize on the claim's lock file, so a take is one step. Python `kith-sessions`, the host's
  `serve/host/src/terminal/claim.rs` and the Rust twin in `core/kernel/src/threads` share one folder and must all use
  that lock. `kernel/tests/kith-threads-race` races them and fails on a second winner.
- Core writer: claim first, lock second. Host: `claim_next`, then the stub's `take`, then `redeem`. Terminal:
  `claim.external`, then the stub locks when claude starts (busy: exit 75, claim given back).
- A claim ends only after its process is gone ("gone means empty"). An abandon is stop, `killpg`, settle, and never
  gives the lock back first.
- A lock-alone run (no core answer) clears every loaded-session marker while holding the lock and before claude
  starts (`core/stub/src/clear.rs`). Clearing before taking the lock reopens the gap. A `warm_procs` row and its
  marker go only for a session the engine closed, never one the host merely stopped serving.
- Claims cutover: each side writes, then re-reads the other's write (the tombstone vs a claim file), so at least one
  sees the other. A refused re-read leaves every taker failing closed until the step is rerun or rolled back.
- `kith kernel threads run` forks and waits, gives the child default signals, an empty mask and only fds 0-2 plus the
  status pipe, forwards TERM and HUP, and runs its post-exit steps even when exec failed.
- Update `Threads.tla` from the code, never to make a row pass.

## Open findings (rows fail on purpose)

1. A session id claude moves to (`/clear`, `/branch`) carries no claim. A claim-only start of the new id runs beside
   the terminal, and the host's lane is judged on the old id until a scan (`code`; `core-forks*` for the core
   writer). Needs a claim that covers the thread, not one id.
2. A send is saved `queued` after `before_send` released the thread lock, so a terminal can start in between; the
   turn is then refused at `start_gate`. No second writer, a failed message.
3. `take_over_inner` re-checks idle, then signals: a prompt or a pid reuse in between gets the SIGTERM. Microseconds;
   no portable atomic fix.
4. A turn queued before a claim-only run can start on a stale cache, since `start_gate` does not sync first.
5. `--held`: in the hand-back gap a third writer can take the claim, so `HandoverNeverRefused` fails (the requested
   run is lost; `OneWriter` holds). The what-if `HandoverAtomic` passes.

The `whatif-fixes` variant shows fixes for 2-4: signal the checked process, sync in `start_gate`, save the send
inside the lock. They are suggestions for the code owners, not model edits.

## Not covered

- Liveness: lost end reports retried, `ending` claims settled, refused hand-overs retried.
- A stub crash between `take` and `redeem` (the writer-lock skill's claims model covers it), a core restart (rule K,
  also writer-lock), a gate flip between the gate read and the claim.
- Time: scan interval, claim wait and exit waits are "any order"; findings are about possible orders.
- Runs that go on unclaimed because the id cannot be locked, warm processes from before the markers, and a key the
  stub took before the host marked it (a lost turn, never a second writer).
- Bounds: one thread, two terminal runs, at most two sends, two session ids; core rows one terminal and one send.
- Import contents, memory, other agents, and the main lane (not a thread).
