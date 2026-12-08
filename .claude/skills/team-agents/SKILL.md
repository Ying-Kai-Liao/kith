---
name: team-agents
description: Model-checks (TLA+/TLC) team agents, a lead working a goal in a room. Use when a change touches serve/host/src/team/, the join hook in chat/room_people.rs, the team token mint in agent/bot/hq.rs, or the goal responders in chat/group.rs. Also for "can a team result be lost or delivered twice?" and "can a goal stall silently?".
---

# Team agents: no lost result, no silent stall

A goal is a row in the host store. The lead (one agent, one lane of the room) hands items to other agents (`kith ask --bg`),
each result comes back to the lead as a durable team notice, and a host sweep (no model turn, every 2 minutes) wakes the lead
when nothing moves and marks the goal stuck after two quiet wakes. These are steps of several actors that a restart can cut
between any two (hand, settle, mark, post, kick, sweep read, sweep commit, Stop, a person joining). That is a question of the
order of steps, so it is checked with TLA+ (TLC), not with tests. The design is `docs/plans/team-agents.md` (rules T2-T8, G1);
the model is `verification/team/Team.tla`. This skill is the only documentation of the model; there is no README.

## Run it

```
verification/team/run.sh                       # every row of checks.tsv, about 35 s on a laptop (19 rows, 4 at a time)
verification/team/run.sh --show VARIANT PROP   # TLC's full output (the counterexample) for one row
verification/team/run.sh --list                # the rows
verification/team/drift.sh                     # which covered files changed since the sync commit
```

CI runs it (job `team-agents`, ubuntu) on pull requests and pushes that touch `verification/team/`, this skill, or the covered
code. `run.sh` exits 0 only when every row of `checks.tsv` (variant, cfg, property, expected pass/fail) came out as expected.
A row that changes is the signal to read this skill and the code, not to edit the table. Tools are the same pinned, sha256-checked
`tla2tools.jar` v1.7.4 and cache (`${XDG_CACHE_HOME:-$HOME/.cache}/kith-verify/`) as thread-writers: `run.sh` asks
`verification/threads/run.sh --tools` where they are; nothing is installed system-wide.

Each `.cfg` is one TLC run: a switch setting (`CAS`, `CommitRecheck`, `DeliverMode`, `Rekick`, `StopEnds`, `QuietBound`,
`QuietIgnores`, `RekickKai`, `StartFails`, `StartBound`) and the properties to check. A row names one property (`all` = the cfg as it is), so each broken
variant is shown to fail the property it is there for.

## Sync commit

The sync commit lives only in `SYNC=` in `verification/team/drift.sh`, which lists the covered files that differ from it (the team module, `store/team.rs`, `agent/bot/team.rs` and the join, token and responder files). Move it on only after you read the changes, updated `Team.tla` or a cfg if the code differs from the model, and `run.sh` is as expected.

## What it checks

Bounds: one goal, two items, at most 2 Kai lines, 1 Stop, 1 person joining, 1 host restart. Liveness uses weak fairness on the
host's own steps (lead turn start and end, member settle, delivery, the sweep's read, commit, rekick and lost-sweep); a person who
joins eventually leaves. Kai, Stop, join, a member dying, a restart and the lead's own choices (hand, done) get no fairness.

| Property | In plain words | Broken variant that fails it |
|---|---|---|
| `NoLostResult` (liveness) | an answered or lost item's result reaches the lead as a notice, unless the goal ended first | `v2a-markfirst`: mark delivered, then post; a restart between loses it |
| `DeliverOnce` | a result is posted once | `v2b-postfirst`: post, then mark; a restart between posts it twice |
| `NoSilentStall` | at rest the goal is done, dropped, stuck or paused, never open and waiting for nothing | `v3-norekick`: no level-triggered rekick, so a lost in-memory kick strands an unseen notice; `base-nokaikick`: the rekick ignores Kai's line |
| `BoundedWakes` | at most 2 quiet wakes with no progress in between | `v6-nobound` |
| `NeverStuckWhileWorking` | the sweep never marks a goal stuck while an item is working | `v1-nocas`: the commit does not compare `progress_seq` |
| `NoItemAfterClose`, `ClosedNoWork`, `GoalTransitions` | no item after done or dropped; Stop ends working asks; only legal goal moves (a dropped or paused goal never turns stuck) | `v4-stopkeeps` (ClosedNoWork); `base-literal-goal` (GoalTransitions) |
| `NothingWhilePerson` | nothing is delivered, handed or kicked while a person is in the room | `v5-checkfirst`: check the room, then post; `base-literal`: the sweep commit does not see a join |
| `OneWriter` | one lead turn at a time on the lane | none (by construction: one `turnRunning` flag and an actor queue; thread-writers covers the code) |
| `NoSilentStall` with `StartFails` | a lead whose start fails (usage out, signed out, gone from the room) is rekicked at most twice per unseen frontier, then the goal is stuck ("the lead didn't start") | `v8-nostartbound`: rekick for ever. `NoLostResult` is not asked in this cfg: a lead that never starts never sees a result |
| `StuckAllSeen` (extra) | a stuck goal has had every wake seen by the lead | `v7-ignorenotice-stuckseen`: a quiet test that ignores unseen notices |

`base` (the design with both fixes) passes all of them in one run of 77,177 distinct states. `v7-ignorekai` and `v7-ignorenotice`
pass the properties above: the quiet test may ignore Kai's line without harm, and ignoring unseen notices is harmless
except for `StuckAllSeen`; keep "no unseen team notice" in the quiet test.

### The two findings the design carries

- **F1 (`CommitRecheck`).** The sweep's compare-and-set on `progress_seq` does not see Stop or a join. A pass that read "quiet"
  before either still committed after it: a quiet notice and a kick with a person in the room (`base-literal`), or a dropped or
  paused goal turned stuck (`base-literal-goal`). The code must either re-check `goal = open` at the commit, or run the whole
  pass under the goal's lock that Stop, join and leave also take (T6.4).
- **F2 (`RekickKai`).** The rekick covers an unseen team notice but must also cover Kai's unseen line. Otherwise a restart that
  drops the in-memory kick between Kai's message and the lead's turn leaves the goal open with Kai unanswered for ever
  (`base-nokaikick`).

## Where the code is not the model's words

The sweep (`serve/host/src/team/sweep.rs`) is the model's read, commit and rekick, with these choices:

- **Seen.** The model's `kaiUnseen` / unseen notice is one number in the row: `lead_seen_seq`, the newest seq of the goal thread when
  the lead's last turn started (`agent/bot/team.rs`). Anything above it that is a team notice (not the `stuck` one) or a line of
  Kai's is unseen, and it survives a restart because it is in the store.
- **The read.** A round reads `(progress_seq, newest thread seq)` before it takes the goal lock; the wake and `stuck` commit under
  the goal lock, the membership lock and the emit lock, in one transaction that re-checks `open`, both numbers and (before it)
  that no person is in the room (`CommitRecheck`). A wake's notice id is `(goal, progress_seq, n)`, so a repeat posts nothing.
- **A join** only pokes the sweep; its pass pauses the goals under the goal lock (goal, then membership, never the reverse), and
  every write of a goal checks the room under the membership lock itself, as the model's atomic join does.
- **Seen at the start, not at the prompt.** `lead_seen_seq` is the thread's newest seq when the turn starts; a notice posted between a
  kick's prompt and that start is marked seen though its text was not in the prompt (the room turn's own prompt reads the thread). The
  model's `LeadTurnStart` marks every notice seen.
- **The stuck count.** `rekicks` is in memory (a restart gives two more); the `stuck_reason` that ends it is stored, and only Kai's line
  clears it (a result or a hand does not reopen it).
- **Waits.** A goal is quiet only a minute after its last write, and a lead is kicked from here at most every 45 s: the timers the
  model leaves out ("the sweep may run at any time").

## Not modeled

- The crash window between `kith ask` and the item row, and the sweep's adopt (T6.6): a hand is one atomic step here. Also `lost` by
  pid and start time (the model's `alive` is a flag), and a member removed from the room.
- `more`, `drop`, `track` and PR results (pr-merged, pr-red, pr-stalled), `capped`, cards (a "needs you" item) and answered
  cards reopening a stuck goal.
- The G2 keys beyond (item, kind), G3 recursion, the G4 churn tripwire (30 items an hour) and spend.
- Run tokens and the membership lock itself. Join, and the delivery and hand checks, are atomic steps, as if they took the same
  lock as `commit_room_post`.
- Room deletion, revoking a member, and more than one goal per room (a lock across goals).
- The 2-minute timer: the sweep may run at any time, and fairness says only that it runs eventually.
- Member runs as anything more than settle or die. Stop kills a working ask at once.
- Rooms with people beyond pause and resume (P5 needs its own model with join, leave and revoke); invitee-access, run-tokens and
  revoke-access cover what a person may reach.

## Update the model

1. `verification/team/drift.sh` names the covered files that changed. Read each change against the rule it implements (the
   design's T-numbers are in the comments of `Team.tla`).
2. If a step's order or atomicity changed (delivery, the sweep's read and commit, Stop, the join hook, the kick), change the
   matching switch or action in `Team.tla`, add a broken variant that fails the property it protects, and a row in `checks.tsv`.
3. Run `verification/team/run.sh`; read a changed row with `--show` before touching the table.
4. Move `SYNC` in `drift.sh` and in this skill to the commit you checked.
