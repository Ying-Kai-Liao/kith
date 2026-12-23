# Multi-agent cowork: goals, tasks and workers

architect, 2026-12-19, revised 2026-12-23 after a two-round review with Codex (relayed by main, Kai's ask). For Kai:
"can these bots use subagents? And multilayer of agent? ... agents working like native claude sessions or even flow
plugin". First read at origin/main 12ae4b8e7; the code cited in the revision re-read at a21234c1e.

**Status: AGREED by Kai, 2026-12-23** ("Agree", to the reviewed version). No code yet. The decisions are in section 8, the
first slice cut into packages in section 6, the model check in section 9, what the review changed in section 10, and how
Orca's workers map to this in section 11.

Builds on: `docs/plans/team-agents.md` (agreed 12-08, **built** P0-P2: `serve/host/src/team/`, `verification/team/`),
`docs/plans/temp-agents.md` + designer board v3 (short-term agents, proposed), `docs/plans/one-bot-model.md` (scratch),
`kernel/bin/kith-ask` (asks, chains), the flow plugin 0.6.130 (`docs/how-it-works.md`), Orca's `orca orchestration`.

## 0. In one paragraph

Kith runs one agent well and lets a room lead hand work to room members (team agents). It lacks what flow and Orca do:
**one goal, worked by several runs at once**, each with a brief, its own worktree, a way to ask up with a default,
supervision, and a reviewer at the end, while Kai sees only outcomes and decisions. The proposal: lift team agents' goal
out of rooms. Any owner run can open a **goal** and becomes its **lead**. The lead hands **tasks** to other agents. A task is a
host row, and each run of it is an **attempt**: one keyed `kith ask --bg`. The host starts each attempt at most once,
gives it an isolated worktree, delivers its result to the lead once, holds everything while the goal is paused, and
sweeps for lost, silent and stuck runs. **Version 1 is flat**: a task fans out with its own native subagents, and when it is
too big for one run it suggests a split to the lead. Tasks that hand tasks come later; the rows carry a parent id from
the start. This is Kith-native flow: flow's rules, Kith's records.

```mermaid
flowchart TD
  K["Kai: 'rebuild the iOS share sheet'"] --> L["lead run (any agent of Kai's)"]
  L -->|"kith goal new"| G[("goal, tasks, attempts: host rows")]
  L -->|"kith task hand coder"| T1["task 1: coder, own worktree"]
  L -->|"kith task hand designer"| T2["task 2: designer, own worktree"]
  T1 -.->|"Agent tool"| N["native subagents (private, same run)"]
  T1 -->|"result, question, or split suggestion"| G
  G -->|"one wake per event"| L
  L -->|"rewritten for Kai"| KC["Kai: one card on the goal"]
  T1 -->|"PR"| R["reviewer + kith-merge (unchanged)"]
  S["host sweep (no model)"] -->|"lost, silent, stuck, end what was cut"| G
```

## 1. What exists today (read this call)

| Fact | Where |
|---|---|
| Every kith agent run is a Claude Code (or other engine) session; on Claude it can use the Agent tool, so native subagents already work inside a run. Kith sees none of them: no identity, memory, app presence | Kith records runs, not their subagents |
| Coder's settings turn the flow plugin off | `agents/coder/role/settings.json:12` (`"flow@flow": false`) |
| Team agents is built: goals and items in the host, items are `kith ask --bg MEMBER -c --as team-<g>-<i>`, delivery once, sweep (lost, quiet, stuck, adopt, G4), PR tracking, Kai's Stop | `serve/host/src/team/mod.rs:1-12`, `kernel/skills/kith-team/SKILL.md`, commits db6390393..4706e47ff |
| A team goal lives only in a room thread, only the room's lead opens items, members get no team verbs (G3: no recursion) | `docs/plans/team-agents.md` T1, T3, T7 G3 |
| An ask chain may go 8 asks deep and cost US$5. The cap refuses the **next** ask in the chain; the run that passed it finishes | `kernel/bin/kith-ask:62-67`, `:247-255` |
| Every ask the host starts for an item begins a new chain at hop 0 (`KITH_ASK_ID` is stripped). Asks that item's run makes inherit its chain, so an item's whole spend is already one `chain_cost` | `serve/host/src/team/asks.rs:62`, `kith-ask:213-222`, `:363-377` |
| An ask's id is random and made at the call, its record written before its process starts. If the caller dies in between, the record stays open with no claimed pid, and nothing calls it lost | `kith-ask:867-880`, `:382-399`, `team/deliver.rs` `lost()` |
| G4 refuses a repeat only while the same brief is still **open** with that member; `more` starts another ask under the same name | `team/verbs.rs` `hand()`, `more()` |
| `kith ask --to` keys a wake by job + text, so the same answer to two questions is one wake | `kith-ask:796` |
| A paused goal opens again as soon as the room is owner-only, whatever paused it | `team/sweep.rs` `sync_room()` |
| A lead turn already queued checks the room's people when it begins, not the goal's state | `agent/bot/room_turn.rs` `begin_room_turn()` |
| What the lead has not seen is found again from the store (notice and mark in one transaction, then an unseen check), for a room's goal thread only | `team/deliver.rs`, `store/team.rs` `team_unseen()` |
| `kith ask -c` on a conversation whose session is busy does not start a run: the text becomes a queued follow-up on that session | `kith-ask` `ask()`, the `running_job` and `writer_live` branches |
| The launch already makes one host call just before the engine starts, naming its ask: `issueAskToken` with `replyTo`. It is best effort: the run goes on without it | `core/kernel/src/permit/issue.rs` `issue_with()`, `serve/host/src/api/cards.rs` |
| `--bg` asks start nothing in the core path: the row carries a turn the host runs | `core/kernel/src/ask/mod.rs:6-8` |
| `--to ID` queues a follow-up for a --bg run's session, delivered when its turn ends; `--answer` hands text to whoever asked | `kernel/bin/kith-ask:10-21` |
| Worktrees exist only as conventions: coder makes its own per job (its skill); `kith ask agent@machine` works in a worktree on `kith/<agent>/<id>` | coder role; `kernel/bin/kith-remote:20-26` |
| Runs in `.claude/worktrees/` are already kept out of the thread list | `core/kernel/src/threads/registry.rs:67-69` |
| Short-term agents (proposed): a proposal card, auto-archive when the goal is done, a message reopens it, worktrees freed on archive, budget per goal | decisions.md 2026-12-19 designer (board v3), `docs/plans/temp-agents.md` |
| The cost ledger's `via` is only `ask` or `schedule`; a helper's cost is booked to the helper, nothing ties runs to a goal | `docs/plans/temp-agents.md` section 7 |

What flow and Orca have that Kith lacks (flow `docs/how-it-works.md`; `orca orchestration --help`):

| Flow / Orca | Kith today |
|---|---|
| Tree: main -> manager per task -> workers -> reviewer; reports wake the parent | one level, room only (team) |
| Brief per worker; worker in its own worktree on `flow/<name>`; PR with a verification section | brief is the ask text; worktree up to the agent |
| `mcp__flow__ask`: questions with options, a recommended default, blocking or not; escalation `for:`; `fyi` decisions with Keep/Undo; standing answers | `ask-kai` from the lead only; nothing below the lead can ask anyone but Kai's cards |
| `mcp__flow__plan`: a DAG, `after`, `until: merged\|reported`, blocked states | none |
| Silent worker: screen unchanged 90 s, terminal back at shell: parent told once | lost (process gone) only |
| Orca: Run, task with deps and parent, `worker-start`, `worker-release` / auto-release on settle, `keep-open`, mailbox `send/ask/reply`, `gate-create`, `--retry-request` idempotency | the ask record and kith-wake cover send/reply; no release, no gates |
| `test_slot`: one heavy check at a time per machine | a convention (`taskpolicy -b`, one at a time) |

## 2. The layers, and when each is right (question 1)

Kai's word "subagents" covers four different things. Only the first exists for every run today.

| Layer | Who it is | Memory | Kai sees | Lives | Right for |
|---|---|---|---|---|---|
| **Native subagent** (Agent tool) | the parent run's helper; no Kith identity | none | nothing (its cost is inside the parent run) | inside one turn | fan-out reading, parallel searches, a second opinion, any result the parent needs **in this turn**. Free, fast, no records |
| **Task run** (a worker) | a conversation of an agent, tagged `goal/task` | the assignee's own (a specialist), or none (`worker`) | counted on the goal card; its questions only when they reach Kai; its outcome | until its task ends (its conversation kept) | one piece of a goal that takes longer than a turn, must run in parallel, needs its own worktree, tools or engine, or must survive the parent's turn ending |
| **Short-term agent** | a named agent with a lifespan | its own | a Chat row, the goal card | until its goal is done (archived) | a goal that takes days and that Kai talks to by name. It is a **lead with a lifespan**: it opens the goal and hands tasks |
| **Permanent agent** | a named agent | its own, forever | Crew | forever | standing roles; also leads (product-lead, pm) and is the usual task assignee |

Rules of thumb for agents (go into the `kith-team` skill, renamed `kith-tasks`):
- Need the answer before this turn ends, and it needs no worktree of its own: **native subagent**.
- Will outlive the turn, needs isolation (worktree, engine, model), or belongs to a specialist: **task**.
- Kai will want to talk to it by name over days: **short-term agent** (Kai's yes, the proposal card).
- A "worker" is not a fourth kind of agent. It is a task run, either of a specialist or (later) of the built-in `worker`.
- A task too big for one run: fan out with native subagents; if that is not enough, or the engine has none, **suggest a
  split** to the lead (C2).

Native subagents stay invisible on purpose: they are the run's scratch paper. Kith does not give them identity,
memory or app presence, and does not try to (a Claude Code internal, and other engines differ). Inside a task run they
work as they do anywhere.

## 3. The rules

### C1. Goal: one outcome, opened from anywhere
- `kith goal new "TITLE" [-p PROJECT] [--budget USD|none] -- BRIEF` from any **owner** run: a 1:1 chat, a terminal, a
  scheduled run, a short-term agent, or a room lead (today's `kith team goal` becomes this). Kai can open one himself
  and name the lead. The agent whose run opens it is the **lead**; the goal keeps the lead's conversation (the **lead
  lane**) as where results go.
- States: `open`, `stuck`, `done`, `dropped`, written only by the host. **Held is not a state**: a goal has a set of
  holds (C5b), and it is held while the set is not empty.
- `done` comes only from the lead and is refused while a task is not closed, an attempt may still be running, a result
  is undelivered, or a blocking question is open. These checks and the write of `done` are one transaction,
  under the goal lock that `hand`, `more` and an answer also take. `dropped`
  comes from Kai (Stop) or the lead.
- A goal opened inside a task's run is refused in v1, with the words "suggest a split instead" (C2). Otherwise a task
  could start a second budget at hop 0 and a tree nobody supervises.
- A room goal is a goal whose lead lane is a room thread (team agents' rules, including "nothing in rooms with people",
  T8). A 1:1 goal delivers into the lead's own chat through the same actor queue. A goal opened from a terminal
  delivers into that session when no writer holds it, else waits; `kith goal show` reads it any time.

### C2. Task, attempt, request: three ids
- `kith task hand AGENT "TITLE" [--until answered|accepted|pr-merged] [-m MODEL] [-H ENGINE] -- BRIEF`, from the lead's
  run only (v1). AGENT is any agent of the owner. The host writes the task with `parent` (the root in v1) and its first
  attempt, and starts it.
- **Request id: the same call twice.** The CLI makes one id per command and sends it with the call. The host keeps it
  with the receipt it answered. The same id again returns that receipt and starts nothing. When the CLI can't tell
  whether the call landed, it repeats it with the same id, and if that fails too it prints `--request ID` to use. G4
  (same agent, same brief) stays as a second net for a lead that simply types the command again.
- **Attempt id: one deliberate run.** `hand`, `more`, a retry, a reassign, and an answer that wakes a waiting task each
  create a new attempt, `<goal>-<task>-<n>`. A task's attempts share one conversation, so they run one after the other:
  a new one is `queued` until the one before it has settled. The oldest unsettled attempt is the current one. An attempt
  is what Orca calls a dispatch (section 11).
- **The ask is keyed by the attempt.** `kith ask --bg --key <attempt>` creates the record if there is none, else returns
  the one there, **settled ones included**. So the host may ask again after any crash and the brief still runs at most
  once. (Review, point 1: my first model counted only runs alive at the same moment. A run that finished before its row
  was marked open was started a second time after a host restart.)
- **Order.** Under the goal lock, one transaction checks the goal is open and not held, writes the attempt as `starting`
  and keeps the request's receipt. Then the keyed ask. Then `starting -> running` only if it is still `starting`. A result
  that comes back while the row is still `starting` is taken as the attempt's result, not dropped.
- **The run gate.** The last step before the engine starts is one host transaction. It passes only when the goal is open and
  not held, this attempt is current and not cut, every earlier run of the task is seen gone, and **this attempt has not
  passed before**. It marks the attempt as passed in the same step. Stop therefore either comes first and nothing
  runs, or finds a running attempt and ends it.
- **Once is counted at the gate, not at the record.** A launcher the gate turns away because of a hold, or because an earlier
  run is still there, exits. It does not wait, since that would keep the conversation locked for the whole Pause. The attempt
  stays `starting`, and the sweep launches it again when nothing blocks it. That is safe even if an old launcher is still
  around after a host restart: both reach the gate and one passes. (Without this rule the agreed text had a hole: the held
  attempt already had its record, so asking again returned the record and the work never started.)
- **Lost** is an attempt that passed the gate and whose process went away without a result. The lead is told and decides on
  a new attempt. It is never run again by itself, because nobody knows how far it got.
- **Tokens name the attempt.** Every verb checks that the attempt is current and the goal open, in the same transaction as
  what it writes. A run that
  was cut, or replaced by a newer attempt, can no longer write anything into the goal.
- **Ending is a request, gone is a fact.** A cut attempt can no longer write into the goal from that moment, but its
  process may live on for a while. The task's next attempt, and the goal's `done`, wait until the host has seen that the
  process and its group are gone. When that can't be shown, the lead is told so. `kith task abandon T` then goes on
  without it: the attempt stays cut, and the next one gets a fresh conversation and a fresh worktree, because the old run
  may still hold its own.
- **Quiet is not a verdict.** A run that says nothing, or whose state can't be read, is reported. It never causes the host or
  a lead's rule to stop, retry, abandon or clean up by itself.
- **Three failed starts.** A launch that fails before the gate for any reason other than a hold or an earlier run still there
  is a failed start, and the sweep tries again. After three in a row on one task the task is `blocked` with the last
  reason, and only Kai's word opens it again. A run that did start and then reported failure does not count. Handing the same
  brief as a new task is no way around it (G4 looks at the brief).
- **Split suggestion.** `kith task split -- "PART" "PART"` ends the turn with a suggestion, not a result. The task stays
  open as `split suggested` and never counts as done. The lead hands the parts and drops or re-briefs the task, or tells it to
  go on as it is.
- **Who owns what.** A task's run owns its answer. The lead owns acceptance (`more`, `drop`, `accept`) and the goal's
  `done`. The reviewer owns merges (`kith-merge`). Kai owns questions that reach him, money and Stop.

### C3. When a task is done, and dependencies
- **The criterion is declared at hand**, not guessed later: `answered` (its answer is enough), `accepted` (the lead says
  so), or `pr-merged`. Default: `pr-merged` for a task that gets a writable worktree, else `answered`.
- An answer from a `pr-merged` task with no PR tracked does not close it. The lead is told "answered, no PR yet" and
  tracks one, changes the criterion, or drops it.
- **Dependencies (`--after T1,T2`) come after v1.** The rules are fixed now so the rows fit:
  - The host starts a waiting task when each dependency met its criterion. It **pins what it started from**: the
    attempt, and the merged SHA or the result text. If that dependency gets a new attempt later, the pin stays and the lead is
    told that the dependant used the older one.
  - `--replaces` moves tasks still waiting on the old one to the new one. A task that already started keeps its pin.
  - A dependency dropped, lost or closed unmerged makes its dependants `blocked`; the lead is told once.
  - The cycle check counts the edges nobody wrote. With nested tasks a parent finishes only after its children, so a
    child that waits on its own parent, directly or through others, is a deadlock and is refused.

### C4. Worktrees, and putting the pieces together
- **Isolate by what the run can write, not by who it is.** At dispatch, a run whose working folder is in a git repo gets its
  own worktree, unless its engine or sandbox **enforces** read-only access there. An "asks first" rule or a role that
  says "never edits" does not count as enforced. When the host can't tell, it isolates. `--in-place` overrides.
- The host makes the worktree on branch `kith/<g>/<t>` from a pinned **input SHA**, kept on the attempt, and runs the
  ask there. Coder's own rule (`agent.md:29`) becomes "use the worktree you were given". A worktree holds committed
  work only: changes lying uncommitted in Kai's checkout are not in it, and the framed brief says so.
- **Siblings.** Each branch starts from its input SHA, so it lacks what a sibling changed since. PRs merge one at a time
  (`kith-merge`). When `kith-merge` says the later one overlaps (exit 4), that task gets a new attempt: merge the base
  in, fix, run the checks. The new SHA needs a fresh approval. Nobody else edits its branch.
- **The whole is checked once, at the end.** The evidence `done` carries for a code goal comes from a SHA that contains
  every part. Parts that were each green are not evidence for the combination.
- **Heavy checks** (full suites, builds, simulators) take turns through one machine slot (flow's `test_slot`; Kith has
  none yet). It is a queue, not a limit.
- **Ending a run and freeing a worktree are separate steps.** A settled attempt releases its session at once. Its
  worktree goes only when it is clean and pushed, the task is closed, and nobody set `keep-open` on the task. Unsaved work is
  kept and shown as Your turn with **Save as draft PR** or **Discard…**. A pushed branch is never deleted.
- `more` on a task whose worktree is gone makes it again from its pushed branch.

### C5. Asking up, deciding, and what reaches Kai
- `kith task ask "QUESTION" -o "a|b|c" --default b [--blocking]` from a task's run goes to the lead. Non-blocking: the asker
  carries on with the default and says so. Blocking: it ends its turn, and the answer wakes it.
- The lead answers, or passes it to Kai with `--up Q -- "TEXT"`, **rewritten** so it makes sense on its own, with its
  options, default and blocking flag. It becomes one card on the goal. Kai may also answer any open question from the
  goal's Decisions page.
- **One answer.** A question goes `open -> answered` once, in one transaction that checks the goal is still open and keeps the choice and who made it. If
  Kai and the lead answer at the same moment, the first to commit counts and the other is told what was chosen. If Kai
  wants something else after that, it goes to the task as a redirect (`more`); the record is not rewritten.
- **Events have ids.** Every result, question and answer is an event with its own id, and what it wakes is keyed by that
  id, never by its text. Two questions both answered "yes" are two wakes, and one event is never two.
  - *To a task:* the answer to a blocking question writes the task's next attempt in the same transaction, so C2's
    keyed ask and run gate cover it. There is no second way to wake a task. (`kith ask --to` keys by job + text today.
    That is a bug in its own right for everyone else who uses it.)
  - *To the lead:* no new outbox. Team agents' notice and mark in one transaction stays, and its check for unseen
    notices is extended to every kind of lead lane.
- While a task's blocking question is open, `more` on that task is refused with "answer the question first".
- A blocking question keeps the goal from `done` until it is answered or withdrawn. When a task is dropped, its open
  questions are withdrawn and their cards close. When the goal is done, open non-blocking questions close as "went with
  the default".
- `kith task decided "DECISION" --why WHY [--instead ALT]` records a reversible choice without asking. Decisions show on
  the goal's Decisions page with Undo naming the other choice; saying nothing keeps them.

### C5b. Holding, steering, and what survives
- **Holds have reasons, and each lifts only its own.** `owner` (Kai's Pause), `people` (a person is in the room, team
  T8), `budget` (C8). The goal goes on when none is left. Today one `paused` state serves everything and lifts itself
  when the room empties, which would undo a Pause of Kai's.

  | While held | New attempts | Lead wakes | Notices | Running attempts |
  |---|---|---|---|---|
  | `owner`, `budget` | stay `starting`, launched when it lifts | wait | written, seen later | finish |
  | `people` | the same | wait | not written until it lifts (T8) | finish |

  A wake is checked when its turn **begins**, in the same transaction that begins it, not only when it is queued. A wake that finds a hold stays owed and is
  sent when the hold lifts; one that finds the goal dropped is discarded. Kai writing to the lead always starts the
  lead's turn, held or not. `hand` and `more` are refused while the goal is held, with the reason. An answer is taken:
  its attempt is written and waits.
- **Stop:** one transaction drops the goal and cuts every attempt. Each sweep then ends every live ask of a cut attempt
  by its key. Worktrees are looked at only after that attempt's run is gone.
- **Redirect:** `kith task more T -- TEXT` is a new attempt on the same conversation, and nothing else restarts. While an
  attempt runs, the text waits for its turn to end.
- **Retry or reassign:** `kith task hand AGENT ... --replaces T` cuts T and starts the new task. Its brief carries T's result
  line and what T said it had already done.
- **Duplicates outside Kith.** Kith makes its own effects happen once: notices, cards, wakes, attempts, merges. It cannot
  know what an agent already did to the outside world inside a run (a send, a charge), which is why nothing is ever
  re-run without the lead deciding it.
- **Shared brief.** Each framed brief carries the goal's brief and the decisions so far. No file or grant is copied in.
- **What survives cleanup.** Attempts keep their result line, agent, brief hash, input SHA, ask id, cost, PR and reviewed
  SHA after the run, the worktree and the conversation are gone (ask records go after 31 days).
- **A failed review never unblocks anything.** `pr-merged` means merged, and only `kith-merge` merges.
- **Promotion is explicit.** A short-term agent becomes permanent only by `kith temp keep`. "Use this team again" (later)
  copies roles and instructions only.

### C6. The built-in `worker` (after the first slice)
- `kernel/agents/worker`, shipped like `scratch`: no memory between tasks, never a Crew row, never another agent's
  package under a new name. Its role is flow's worker rules: build the brief in your worktree; open a PR with a "How it
  was checked" section; ask up with a default instead of stopping; never merge; suggest a split when the brief is too
  big. Engine and model per task (`-H`, `-m`).
- The first slice uses the specialists that exist. A worker is needed once a goal has work no specialist owns.

### C7. Supervision (the sweep, extended)
Team T6 per goal (results, lost, unseen, quiet with the CAS on `progress_seq`, stuck after 2, G4), plus:
- **Silent.** A running attempt whose activity has not moved for 20 minutes: the lead is told once, with its last
  activity line. A notice, not a kill.
- **Never started.** An attempt that never passed the gate and has no launcher left is launched again, three times at most (C2).
- **Cut.** Every live ask of a cut attempt is ended, on every pass, by key.

### C8. Money and runaway guards (the only limits)
- **Attribution without a new tag.** An attempt's ask is the root of its chain, and every ask its run makes inherits that chain. So
  an attempt's spend is its `chain_cost`, and a goal's spend is the sum over its attempts plus the lead's turns that a
  goal wake started. The lead's ordinary chat is not counted. The host copies the cost to the attempt when it settles.
- **Hops.** The host passes the goal's hop count into each ask it starts, so a chain that runs through a goal goes on
  counting instead of starting again at zero.
- **The budget is soft.** At 80 % the goal card says so. At 100 % the `budget` hold goes on and Kai gets one card: raise,
  or stop. Nothing running is cut and nothing is reserved ahead. **The overshoot is every turn already in flight, plus
  what the ledger has not booked yet**: at $19 of $20 with four parallel $2 turns, the goal ends at $27.
- Inside a goal the goal's budget replaces the US$5 chain cap, which otherwise refuses a task's own asks once the task
  itself has cost $5.
- **Runaway guards:** G4 (the same brief already open; 30 tasks in an hour is stuck), the 8-hop guard, the quiet bound.
  No limit on parallel tasks, no approval to hand.
- **No access ceremony for the owner.** Handing out a task raises no card. Each task runs with its own agent's package and
  settings, never the lead's. The cards in a goal are a question that reached Kai, money, and a tool approval the agent's own
  settings already ask for.
- **The person a goal is for** is fixed at `goal new`. v1 is owner goals only.

### C9. What Kai sees (designer, section 7)
The goal, never the steps: a goal card (title, lead and the faces working now, progress, what needs him, what was
made), a Decisions page with Undo, one Feed post per goal (done, or needs you; none when it opens), a Work row of kind
`goal`. Briefs, task turns, notices and quiet wakes are never shown. Host rules the card needs (designer):
- **Progress counts the lead's tasks.** When nested tasks come they roll into their parent, so the bar never goes
  backwards. A task that suggested a split counts as not done. A lead may set its own measure (`kith goal progress "7 of 12 screens"`).
- **Who's working** is the set of agents with a live run anywhere in the tree, de-duplicated (coder on two tasks is one
  face); the built-in `worker` has no face and is sent as a count.
- **Workers live under their tasks in Work**, never in the chat roster; a short-term agent Kai talks to keeps its chat
  row while working (v3).
- **Dependencies show only as "waiting on X" lines** on the part that waits, never as a graph (no steps).
- **The card also carries** the owner of each top-level part, waiting decisions, combined spend and limit, and the
  deliverables. On done it leads with the deliverable, how it was verified (the reviewed SHA, when a reviewer ran;
  never filled in otherwise) and unresolved issues.
- **One goal in a room has one accountable lead** (team T1, unchanged).

## 4. Multi-layer: how deep, who owns what (question 2)

**Version 1 has three layers:** the lead, its tasks, and each task's native subagents. Kai asked for more layers, and the
review argued for proving the flat shape first. I agree: every hard case found so far (a run started twice, Stop during a
launch, a pause that undoes itself) is already there with one level, and nesting multiplies them.

| Layer | Opens | Budget | Access | Cleanup |
|---|---|---|---|---|
| Kai | goals, Stop, Pause, answers | sets the goal's budget | everything | Stop drops the goal |
| Lead (permanent or short-term) | tasks | spends from the goal | its own package | `done` needs every task closed; a short-term lead is archived on done (v3) |
| Task (a specialist, later also `worker`) | nothing in v1; suggests a split | the same goal | its own package | session released when it settles, worktree by C4 |
| Native subagent | nothing in Kith | inside its run's cost | its run's | ends with the turn |

- A split suggestion gives the effect of a second layer: the lead hands the parts, so everything stays visible and
  supervised in one place. It costs one extra lead turn.
- **Nested tasks later** need no data change (`parent` is there). They bring back the cascade over a subtree, questions
  passed up more than one level, and the parent-waits-for-child edges in the cycle check. `model/Tree.tla` keeps those
  rules checked. The 8-hop guard is their backstop, not a target.
- Native subagents depend on the engine. A task on an engine without them has only the split suggestion.

## 5. Flow inside Kith, or Kith-native flow? (question 4)

**Recommendation: Kith-native.** Take flow's rules, not its code.

- Hosting flow means a Claude Code main session holding `flow:manager` and `flow:worker` as its own background
  subagents, state in `<repo>/.git/flow`, a TUI pane and inbox. A Kith run is headless and ends with its turn; flow's
  tree would die with it, cost lands on the parent, and the app sees nothing. It also contradicts the runtime design's
  "no session depends on a terminal". Coder already turns the plugin off.
- Kith already has more than half of flow's machinery, model-checked: jobs (asks), single-writer lanes, delivery once,
  the sweep, cards, Work, Feed, PR tracking, the reviewer and `kith-merge`. The missing parts (tree, deps, worktrees,
  ask-up with defaults, `worker`, silent detection) are additions to team agents, not a new system.
- Flow stays Kai's terminal tool and keeps building Kith as it does today; nothing in flow changes. Later, flow's pane
  could read `kith goal show --json` and become a terminal client of the same records (O5).
- What is borrowed from Orca's workers, and what is not, is in section 11.

## 6. Build order (question 5: the minimum first slice)

| S | What | Must be shown to work |
|---|---|---|
| **S1 (first slice, O7)** | One owner chat opens a goal from the CLI and hands it to **two existing specialists**, each in its own worktree: goal, task and attempt rows with `parent`, request ids, keyed asks, the run gate, attempt tokens, holds with reasons, spend per goal. Host read methods `goals` and `goal`, and **one live Work row** with spend, Stop, Pause and a question for Kai when there is one. It ends in one deliverable with real verification evidence | A host restart after a very fast answer runs nothing twice. A pause while a wake is queued starts nothing and loses nothing. A Stop during a launch leaves nothing running |
| S2 | Questions from tasks and decisions with Undo (C5), silent, split suggestions, `--replaces` | two equal answers to two questions are two wakes; Kai and the lead answering at once is one answer |
| S3 | The goal card in the chat, the Decisions page, the Feed post; the machine slot; the built-in `worker` | |
| S4 | Dependencies (C3) | pins, rebinding, blocked |
| S5 | Short-term agents as leads (temp-agents T1 + board v3) | lifespan vs goal |
| Later | Nested tasks; goals for invited people; "Use this team again" | |

In S1 a task's question comes back as its answer, as today, and the lead can already put one to Kai (team's `ask-kai`).
Room goals move onto the same rows in S1, and `kith team` stays as an alias, so there is one engine and not two.

### S1 in packages

Each package is one worker and one PR. Nothing is started by this document. **P0 comes first**: no package that starts, stops or
holds a run is briefed before its rules pass the model.

```mermaid
flowchart LR
  P0["P0 model check"] --> P1["P1 keyed ask"]
  P0 --> P2["P2 rows"]
  P1 --> P3["P3 start, gate, Stop"]
  P2 --> P3
  P3 --> P5["P5 goals from any owner run"]
  P3 --> P4["P4 holds and spend"]
  P3 --> P6["P6 worktrees"]
  P5 --> P7["P7 host reads"]
  P4 --> P7
  P7 --> P8["P8 Work row, Mac"]
  P7 --> P9["P9 Work row, iPhone"]
  P6 --> P10["P10 one real goal"]
  P8 --> P10
  P9 --> P10
```

| P | What | Where | Must stay true |
|---|---|---|---|
| **P0** | The rules of C2, C3 `done`, C5 answers and C5b as a TLA+ model, with a broken variant for each. **Done**, section 9 | `model/` in architect's design folder | |
| **P1** | `kith ask --bg --key K`: makes the record or returns the one there, settled ones too. With a key it never turns into a queued follow-up on a busy session: it says "busy" and makes nothing. A record with no claimed pid and no launcher left reads as "never started" (today it stays open for ever), and the host can launch that same record again. `--hop N` starts a chain of its own at hop N. A mark that a goal's budget stands in for the chain cap, refused from an agent's own run as `--cap` is | `kernel/bin/kith-ask`; the same in its Rust twin (`core/runtime/src/asks/`, `core/kernel/src/ask/`, `core/api/`), or the switch to it would lose the key | one record per key, for ever; an ask without the new words behaves as today |
| **P2** | Rows for goal, task (with `parent` and criterion), attempt, request receipt and hold. Today's team goals and items move onto them, and `kith team` works as before | `serve/host/src/store/team.rs`, `store/schema.rs`, `serve/host/src/team/` | only the host writes state; a live room goal survives the upgrade; nothing Kai sees changes |
| **P3** | The start path: attempt written as `starting`, keyed ask, `starting -> running`; the run gate; a token that names its attempt; launching again what never passed the gate; Stop that cuts all, ends by key every pass and waits for gone; three failed starts; `abandon` | `team/verbs.rs`, `team/sweep.rs`, `team/deliver.rs`, `team/asks.rs`; the gate at the launch's host call (`core/kernel/src/launch/exec.rs`, `permit/issue.rs`, `serve/host/src/api/cards.rs`), for every engine | an engine starts at most once per attempt; nothing starts after Stop; an attempt's run whose gate gets no answer does **not** start, while every other run keeps going without a host as today |
| **P4** | Holds with reasons, Kai's Pause and Resume, wakes checked when their turn begins, spend per goal, the soft budget and its card, hops passed on | `team/sweep.rs` `sync_room()`, `agent/bot/room_turn.rs`, `chat/group.rs`, `team/`, the card | each reason lifts only itself; nothing owed is lost; Kai's own line always gets a turn; nothing running is cut for money |
| **P5** | `kith goal new, show, done, drop, ask-kai` and `kith task hand, more, drop, accept, show` from any owner run: a 1:1 chat, a terminal, a schedule. Results reach that lane, with the unseen check for each kind. A goal inside a task's run is refused | `core/kernel/src/permit/team.rs`, `runauth/team.rs`, `runauth.rs`, `team/scope.rs`, `agent/bot/hq.rs`, `team/deliver.rs`; skill `kernel/skills/kith-team` -> `kith-tasks` | owner runs only, never a guest, a bot or a room with people; the scope comes from the host's rows, never from the request |
| **P6** | A worktree per writing task, kept across its attempts, from a pinned input SHA, by what the run can write (C4), `--in-place`, `keep-open`; released only when clean, pushed and closed; unsaved work kept | a new module under `serve/host/src/team/`; `-C` on the ask | unsaved work is never deleted; a pushed branch is never deleted; unknown means isolated |
| **P7** | Owner methods `goals`, `goal`, `goalStop`, `goalPause`, `goalResume`, `goalBudget`, and a `goal` row in `workItems` | `serve/host/src/api/work.rs`, `team/api.rs`, `serve/host/crates/wire/src/rpc.rs`, the generated contracts | owner only; an older app ignores the new row kind; the row says only what C9 allows |
| **P8** | The live row on the Mac: lead's face, "1 of 2 parts, 1 working", spend, Stop, Pause, Your turn | `apps/desktop/src/renderer/views/work/`, `store/work-projects.ts` | no steps, no briefs, no agent-by-agent list |
| **P9** | The same on iPhone | `apps/ios/Kit/Sources/KithUI/Work/`, `KithKit/Work/`, `Models/WorkItem.swift` | the same |
| **P10** | One real goal on Kai's Mac: chat -> CLI goal -> two existing specialists -> live row -> one deliverable checked at a SHA that holds both parts | no new code; fixes go back to their package | the three proofs below |

The three proofs, done on the built thing in P3 and P4 and again on the real goal in P10:
1. **Restart after a fast finish.** An attempt answers before its row says `running`, and the host restarts there. One run, one
   result, delivered once.
2. **Pause with a wake queued.** Kai pauses while the lead's wake waits. No lead turn and no attempt starts. On Resume the wake
   arrives once.
3. **Stop during a launch.** Kai stops between the ask's record and the engine's start. No engine runs, or it runs and is seen
   gone; nothing is left behind.

Notes for whoever briefs them:
- P1 and P2 can run side by side, then P5 and P6 beside P4, then P8 and P9.
- P2 to P5 touch files the built model covers (`verification/team/drift.sh`), so each of them updates that model from its
  code. The model in this folder checks the design, not the code.
- New verbs live in the host and the Rust program. `kith-ask` gets only P1's words.
- A small fix of its own, not in the slice: `kith ask --to` drops a second message with the same text to the same job.

## 7. How it looks (designer)

designer, 2026-12-19, concepts only, not agreed. Board: https://claude.ai/artifact/7SvNiV3CEWvXGghuT31bN5 (source
`~/Workspace/design/kith/goal-cowork/`).

One goal card, the same wherever the goal lives (team P3 + short-term v3).
- **Card:** header, title, "Parts done 2 of 4", a working row, then rows only for Your turn, decisions and what was
  made ("2 PRs merged · latest…"), footer "Since 9:10 · $6.40 of $20". Stop goal sits in the ⋯ menu.
- **Working row:** faces of the agents working now, one per agent across every layer, then workers as a count
  ("coder, designer + 2 workers"). No live who-does-what list: that is a step list.
- **Permanent lead:** the card sits in its 1:1 chat where the goal opened; the chip under the name says
  "kith · Share sheet 2 of 4" while it is open. Room thread: card at the top, "Goal · led by coder".
- **Short-term lead:** card at the top of its own chat, hourglass on the face, "Goal · archives when done"; on done it
  archives (v3). A permanent lead's card just turns "Goal done".
- **Your turn:** one card shape, also answerable on its Feed post. A question shows its options with the recommended one
  filled; one tap answers; the last line says "Going ahead with X until you answer" or "Waiting on you". Budget used:
  Add $10 / Stop goal. Stuck: Try again / Stop goal. Unsaved work: Save as draft PR / Discard….
- **Decisions:** a row "3 decisions · 1 new" opens a page: "Being decided" (questions inside the tree with the default
  they will take; Kai may pick) and "Made" (one sentence and why each, Undo naming the other choice).
- **Feed:** one post per goal, updated in place, only when it needs Kai or is done. **Work:** one row per goal under its
  project, the lead's face and "2 of 4 parts · 4 working" or "Your turn: …".
- **Layers are never shown.** Tasks, child tasks and native subagents reach Kai only as faces, counts, decisions and
  outcomes.

Designer's risks: faces plus a count say "busy" but not on what; showing the tree's open questions invites Kai to
override them; in a permanent agent's chat the card scrolls away, and several open goals crowd the chip.

Designer's biggest missing interaction, for later (after S3): **steering one part**. A "Send back…" action on a made
row (a PR, a page, a part) opens the lead's chat with that item quoted; the lead re-briefs only that part (`kith task
more`). Kai keeps talking only to the lead; no per-agent controls.

Related, out of this design's scope (from the same Orca review, `Kith-design-review.html`): onboarding, a morning
summary, repeat-on-schedule (routines exist), sharing or reusing teams across accounts.

## 8. Decisions (Kai, 2026-12-23)

| | Settled |
|---|---|
| O1 names | `goal` and `task`; `kith team` stays as an alias in rooms |
| O2 budget | US$20 per goal by default, soft, changeable, `none` allowed. The overshoot is said (C8) |
| O3 workers | the specialists that exist first; then a built-in `worker` without memory; never `self` |
| O4 who opens a goal | any owner run, and Kai, with no gate. Making a short-term agent keeps Kai's tap |
| O5 flow | stays independent |
| O6 worktrees | by whether the run can write the repo; unknown is isolated; an explicit override (C4) |
| O7 first slice | the visible one: owner chat, CLI goal, two existing specialists, a live Work row with spend, Stop and the question for Kai, one deliverable with its evidence, and the three proofs. Nesting, dependencies and the new worker come later |

## 9. Verified

The rules were model-checked before anything is built (TLA+, `model/Attempt.tla` and `model/TreeB.tla`, results in
`model/results2.md`; `model/` is in architect's design folder, `agents/architect/files/kith/designs/2026-12-19-multi-agent-cowork/`).
This checks the design, not code.

| Rule | Holds | What happens without it |
|---|---|---|
| An engine starts at most once per attempt | yes | the ask ignores settled records, or the gate forgets it already passed: a second run |
| One request makes one attempt | yes | no receipt kept: the repeated call hands the work twice |
| Nothing starts after Stop or while held | yes | no gate, or a wake checked only when queued: a run or a lead turn starts anyway |
| After Stop everything ends | yes | a blind "running" write, or an answer that doesn't look at the goal: work under a stopped goal |
| A pause lifts only by its own reason | yes | one flag: a person leaving undoes Kai's Pause |
| Nothing owed is lost | yes | no unseen check, or answer and next attempt written apart: the lead or the task waits for ever |
| One answer, one next attempt | yes | the second answer overwrites the first |
| A cut run can't write | yes | tokens that name only the goal |
| A task's runs never overlap | yes | "asked to stop" taken for "gone" |
| `done` means everything is closed | yes | an open question, or a run still ending, under a finished goal |
| A fast result counts | yes | it is called lost |

The design passes every run (states): one task with every optional event 222,272; the same with a follow-up and a cut 251,175; the blocking
question with Kai and the lead both answering 1,043,631; two tasks side by side 416,453; question and follow-up together, with
Stop, cut and restart only, 141,601; all of it on two tasks, with Stop and cut only, 430,796. Question and follow-up together with
**every** event was too large and did not finish. The nested tree with the keyed ask passes at 191,586.

Each of the 20 variants with one rule taken out fails on the rule it lost, within 298 states. The situations that matter were
also shown to be reachable, so the passes are not empty: Stop between the record and the gate, Pause with a wake queued, a
result before `running` followed by a restart, Kai and the lead answering together, and two launchers of one attempt.

**What the model added to the agreed text** (all in C1, C2, C5 and C5b now):
1. A held attempt could never start again: it already had its record. Now "once" is counted at the gate, and the sweep launches
   what never passed it.
2. A cut run may live on for a while. The next attempt and `done` now wait until it is gone.
3. Four checks must be in the same transaction as their write: the request's receipt, the start of a lead's wake, a task's
   verb, and `done`.

Not in the model: worktrees and PRs, the `accepted` and `pr-merged` criteria, `--replaces`, dropping one task, splits,
non-blocking questions and passing one up, the budget, silent and stuck, the three-failed-starts count, `abandon`, and more
than one goal. My first model (`model/Tree.tla`, 2026-12-19) covered the nested tree. It passed while a task could still
run twice, one run after the other, because it only looked for two at the same moment. `TreeB.tla` is the same tree with
that check and the keyed ask.

## 10. What the review changed (2026-12-23)

| Point | Change | Where |
|---|---|---|
| 1 Duplicate runs one after the other | request id, attempt id, asks keyed by attempt with settled ones included | C2 |
| 2 Stop and Pause against queued work | run gate, wakes checked when they begin, tokens per attempt, holds with reasons | C2, C5b |
| 3 Delivery | no new outbox; events have ids; one atomic answer; unseen check for every lead lane | C5 |
| 4 Dependencies | criterion declared at hand; pins; rebinding; unwritten edges in the cycle check | C3 |
| 5 Integration | pinned input SHA, one integrator per branch, evidence from a SHA with every part, machine slot, session and worktree released separately | C4 |
| 6 Lineage and budget | spend by chain, hops carried through the host, soft budget with the overshoot stated, no goal inside a task | C1, C8 |
| 7 Depth | flat v1, split suggestions, `parent` stored now | C2, 4 |
| 8-10 | O1 to O7, settled by Kai the same day | 8 |

Where this differs from the review:
- **Combined checks.** The review asks for a rerun and a fresh review for every later sibling. Kai chose on 2026-12-08 that a
  green PR whose files don't overlap the newer base may merge as it is (`kith-merge`, overlap rule). This design keeps
  his rule: rerun and fresh approval on overlap, and one check of the whole before `done`.
- **The deadlock example.** "A hands C, and A waits on C" is how every parent works, and it ends. The deadlock is a child
  that waits on its parent. The check is the same.
- **The goal tag.** Spend needs no new tag in the ledger, since the chain already ties a task's asks together. Only the
  hop count has to be passed on.

## 11. Reference: Orca workers

Kai, 2026-12-23: "You can take Orca's subagents as ref." Read from Orca's own orchestration guide and its recovery reference
(1.4.x). Kith keeps Orca's names where they cost nothing.

| Orca | Kith | Same? | Why |
|---|---|---|---|
| Run | goal | close | a goal also has a budget, holds, Kai's card and one Work row |
| Task | task | same | |
| Dispatch | attempt | same | one deliberate run of a task; the id every token and result carries |
| `--retry-request ID` replays the first result | request id and its receipt (C2) | same | |
| `--retry-of` the newest failed dispatch, on the same task | `more`, or a retry: a new attempt on the same task | same | placement is not inherited in Orca. In Kith the conversation is, unless the old run was abandoned |
| Retry only after the cause changed | told to the lead, not enforced | close | Kith can't judge a cause; the breaker is the backstop |
| Breaker: three failed starts in one chain, reopened only by the user | the same three, the same reopening (C2) | same | a worker's own "failed" doesn't count in either |
| New worktree, `new-child` nested under the coordinator's | a worktree per writing task, from a pinned SHA (C4) | differs | Kith isolates by what a run can write, and a lead in a chat has no worktree to nest under |
| `worker_done` with `succeeded` or `failed` | the ask settles; the task closes by its declared criterion (C3) | differs | in Orca success unblocks what waits even when the report lists problems. Kith says the gate out loud: answered, accepted or merged |
| `ask` ends the turn and Orca wakes it; `reply --id` | a blocking question, and one atomic answer (C5) | same | in Kith the answer is a new attempt, so the same gate and hold rules cover it |
| `send --to dispatch:D` reaches a finished worker | follow-up: `kith task more` | same | it waits for the running turn to end |
| `worker-stop`; `stop_unknown` when it can't be shown | Stop or drop, then seen gone (C2) | same | asking to stop and being gone are two things |
| `worker-abandon`: fence and settle, no claim that it exited | `kith task abandon` | same | the next attempt gets a fresh conversation and worktree |
| `stopReason` lost (look first) or exited (shown) | `lost` or settled | same | silence is never a reason to stop, retry, abandon or clean up |
| Auto-release when settled, `worker-keep-open` | session released on settle; `keep-open` for the worktree | close | Kith's conversation is kept anyway; only the worktree needs a flag |
| `worker-read` reads any transcript | `kith task show`, for the lead | differs | Kai sees outcomes and decisions, not transcripts. He can still open the conversation |
| The coordinator wakes only for done, questions, handoffs and replies | the lead's wakes, one per event (C5) | same | no polling in either |
| Workers are terminals | headless runs | differs | a Kith run ends with its turn; no terminal has to stay open |
| State in Orca, on one machine | rows in the host | differs | they carry each agent's own access, the goal's budget, and reach Kai's phone |
