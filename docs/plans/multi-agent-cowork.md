# Multi-agent cowork: goals, tasks and workers

architect, 2026-12-19, for Kai (after the short-term agent board v3: "can these bots use subagents? And multilayer
of agent? ... agents working like native claude sessions or even flow plugin"). Read at origin/main 12ae4b8e7.

**Status: PROPOSED, not agreed.** No code. Open decisions are the `open:` lines in section 8. Model check: section 9.

Builds on: `docs/plans/team-agents.md` (agreed 12-08, **built** P0-P2: `serve/host/src/team/`, `verification/team/`),
`docs/plans/temp-agents.md` + designer board v3 (short-term agents, proposed), `docs/plans/one-bot-model.md` (scratch),
`kernel/bin/kith-ask` (asks, chains), the flow plugin 0.6.130 (`docs/how-it-works.md`), Orca's `orca orchestration`.

## 0. In one paragraph

Kith already runs one agent well and lets a room lead hand work to room members (team agents). What it lacks is the
thing flow and Orca do: **one goal, worked by a tree of runs**, each with a brief, its own worktree, a way to ask up
with a default, dependencies, supervision and a reviewer at the end, all of it running on its own with Kai seeing only
outcomes and decisions. The proposal: lift team agents' goal out of rooms and let it grow a tree. A **goal** can be
opened by any owner run (a 1:1 chat, a terminal, a schedule, a short-term agent, a room lead). Its **tasks** are
ordinary `kith ask --bg` runs, as team items are today, and **any task's run may hand out tasks under itself**. The
host keeps the tree, starts tasks whose dependencies are done, makes each code task's worktree, routes questions up
the tree (answered at the lowest level that can, Kai only when it reaches the top), delivers each result to the parent
once, and sweeps for lost, silent and stuck runs. A built-in `worker` agent (like `scratch`) does briefs that no
specialist owns. Native subagents stay what they are: a run's private helpers. This is Kith-native flow: flow's rules,
Kith's records.

```mermaid
flowchart TD
  K["Kai: 'rebuild the iOS share sheet'"] --> L["lead run (any agent; 1:1 chat, room, short-term agent)"]
  L -->|"kith goal new"| G[("goal: host rows")]
  L -->|"kith task hand coder ... --worktree"| T1["task: coder, worktree kith/g7/t1"]
  L -->|"kith task hand designer ..."| T2["task: designer"]
  L -->|"kith task hand worker ... --after t1"| T3["task: worker (waits for t1)"]
  T1 -->|"kith task hand worker 'tests'"| T11["child task: worker, own worktree"]
  T1 -.->|"Agent tool"| N["native subagents (private, same run)"]
  T11 -->|"kith task ask (default b)"| T1
  T1 -->|"kith task ask --up"| L
  L -->|"kith task ask --up (root)"| KC["Kai: one card on the goal"]
  T1 -->|"PR"| R["reviewer + kith-merge (unchanged)"]
  S["host sweep (no model)"] -->|"deliver once, start ready tasks, lost/silent/stuck"| G
```

## 1. What exists today (read this call)

| Fact | Where |
|---|---|
| Every kith agent run is a Claude Code (or other engine) session; on Claude it can use the Agent tool, so native subagents already work inside a run. Kith sees none of them: no identity, memory, app presence | design input; Kith records runs, not their subagents |
| Coder's settings turn the flow plugin off | `agents/coder/role/settings.json:12` (`"flow@flow": false`) |
| Team agents is built: goals and items in the host, items are `kith ask --bg MEMBER -c --as team-<g>-<i>`, delivery once, sweep (lost, quiet, stuck, adopt, G4), PR tracking, Kai's Stop | `serve/host/src/team/mod.rs:1-12`, `kernel/skills/kith-team/SKILL.md`, commits db6390393..4706e47ff |
| A team goal lives only in a room thread, only the room's lead opens items, members get no team verbs (G3: no recursion) | `docs/plans/team-agents.md` T1, T3, T7 G3 |
| An ask chain may go 8 asks deep and cost US$5 (money guard, exit 4, a Needs-you card) | `kernel/bin/kith-ask:62-67` |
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
- A "worker" is not a fourth kind of agent. It is a task run, either of a specialist or of the built-in `worker`.

Native subagents stay invisible on purpose: they are the run's scratch paper. Kith does not give them identity,
memory or app presence, and does not try to (a Claude Code internal, and other engines differ). Inside a task run they
work as they do anywhere.

## 3. The rules

### C1. Goal: one outcome, opened from anywhere
- `kith goal new "TITLE" [-p PROJECT] [--budget USD]` from any **owner** run: a 1:1 chat, a terminal, a scheduled run,
  a short-term agent, or a room lead (today's `kith team goal` becomes this). Kai can open one from the app or CLI and
  name the lead. The agent of the run that opens it is the goal's **lead**; the goal records the lead's conversation
  (the **lead lane**) as where results go.
- States as team agents T2: `open`, `stuck`, `paused`, `done`, `dropped`, written only by the host. `done` only from the
  lead, refused while any task in the tree is open or any result undelivered. `dropped` from Kai (Stop) or the lead.
- The goal is the unit Kai sees, pays for and stops. Everything below is the lead's business.
- A room goal is a goal whose lead lane is a room thread (team agents unchanged, including "nothing in rooms with
  people", T8). A 1:1 goal delivers into the lead's own chat lane through the same actor queue (one writer per lane).
  A goal opened from a terminal delivers into that session when no writer holds it, else waits, as `--bg` answers do
  (`kith-ask:437-474`); `kith goal show` reads it any time.

### C2. Task: a piece of the goal, and the tree
- `kith task hand AGENT "TITLE" [--worktree] [--after T,...] [-m MODEL] [-H ENGINE] -- BRIEF` from the lead's run, or
  **from any task's run**: the new task is a child of the caller's task. AGENT is any agent of the owner, or `worker`.
  The ask stays the job record: `kith ask --bg AGENT -c --as goal-<g>-<t> -p <goal project> -- <framed brief>`.
- **Row first, then the ask (model fix F1, replaces team T3's ask-then-row order for tree tasks).** Under the goal lock,
  check the caller's task and the goal are open and write the child row as `starting` (or `waiting` with `--after`) in
  the same transaction. Then start the ask. Then, in one transaction, move `starting -> open` only if the row is still
  `starting`; if not, a drop landed and the cascade ends the ask. A retried hand finds the row (G4 counts `starting`
  as open) and is refused. A `starting` row with a live ask by its name and no start in flight is adopted (`-> open`);
  one with neither is started again. `kith task more` and re-handing a blocked task follow the same order.
  (The ask-first order of team T3 let a Stop land between the ask and the row, so a task ran on under a dropped goal;
  a restart in that window ran one hand twice.)
- **Scope comes from the token, never the request.** The host mints each task's run a token carrying
  `task = {goal, task, for}`. Every `kith task` verb acts only on the caller's own task and its subtree: hand children,
  `more`, `drop`, `track`, `show`, answer questions addressed to it. The lead's token carries `task = {goal, root}`.
- **Who owns what.** A task's run owns its answer. Its parent owns the task's acceptance (`more`, `drop`, or leave it).
  The lead owns the goal's `done`. The reviewer owns merges (`kith-merge`, unchanged): no lead or task ever merges.
  Kai owns blocking questions that reach the top, money, and Stop.
- A task's state is derived as team T4 (working, answered, lost, needs you, PR open/red/merged/closed) plus `waiting`
  (its `--after` tasks not done) and `blocked` (a dependency dropped or failed).
- A task with open children is not finished: its run's answer is delivered, but its parent sees it as "answered, 2
  children open". **Done (goal) is refused while any row in the tree is `starting`, `waiting`, `open` or `blocked`, or
  any ask named `goal-<g>-*` is live**, a dropped task whose ask the cascade hasn't ended yet included (model F3: a
  done checked on top-level rows only, or on rows alone, let a task run under a done goal).
- A `lost` task's children keep running (lost is not a drop); its parent decides.

### C3. Dependencies (flow's plan)
- `--after T1,T2` holds the task as `waiting`. The sweep starts it when every dependency is done: `answered` with
  nothing open under it for a task with no PR, `PR merged` for a tracked PR (flow's "done means merged"; `--until
  answered` overrides). The start moves `waiting -> starting` under the goal lock, then follows C2's row-first order
  (model F2: a "start, then mark open" let a Stop in between leave the task running). The brief it
  starts with gets the dependencies' result lines appended. The host starts it; nobody has to remember to.
- A dependency dropped, lost or closed-unmerged makes the waiting task `blocked`, and the parent is told once. The
  parent re-hands, `more`s the dependency, or drops the blocked task. A cycle or an unknown id is refused at hand.

### C4. Worktrees (isolation by default for code)
- `--worktree` (default on when the goal's project is a git repo and AGENT is coder or worker) makes the host create a
  worktree on branch `kith/<g>/<t>` from the project's base before the ask starts, and run the ask with `-C` there:
  where coder keeps them today (`<assignee home>/files/<ID>/worktrees/<job>/`, coder `agent.md:91`), and for `worker`
  under the kith cache (as `kith-remote`'s handoff worktrees). Its PR is opened from that branch. Coder's own per-job
  worktree rule (`agent.md:29`) becomes this.
- Two open tasks of one goal whose branches change the same file are flagged to their parent as a notice before
  either PR reaches the reviewer (later than S1). At merge, `kith-merge` already refuses a SHA whose newer base overlaps
  the PR (exit 4), and merges only the exact approved SHA with its required checks green.
- Released when the task ends and the tree no longer needs it: clean and pushed, removed (Orca's auto-release, flow's
  cleanup). Not clean or not pushed: kept, and the goal card shows "unsaved work in <task>" as Your turn with
  **Save as draft PR** (the host commits, pushes and opens a draft, then releases) or **Discard…** (designer: a kept
  worktree has no end; a draft PR is visible and frees the disk).
- `kith task more T` on a task whose worktree was released makes it again from its pushed branch first.

### C5. Asking up, deciding, and what reaches Kai (flow's inbox, as Kith records)
- `kith task ask "QUESTION" -o "a|b|c" --default b [--blocking]` from any task run. The question goes to the **parent**
  as a notice in the parent's lane (the lead lane for a top-level task). Non-blocking: the asker carries on with the
  default and says so in its answer. Blocking: the asker ends its turn; the answer wakes it (`kith ask --to`'s path,
  exactly once).
- The parent answers (`kith task answer Q CHOICE`) or passes it up (`kith task ask --up Q`): the same question moves to
  its own parent, linked to the original. A question the lead passes up becomes **one card on the goal** for Kai
  (team's `ask-kai` is this case). The lead must **rewrite it for Kai** (`--up Q -- "TEXT"`: it has to make sense on its
  own, with options and a default) and it keeps the blocking flag, so the card says "Going ahead with X until you
  answer" or "Waiting on you" (designer). Kai's answer closes it at every level and wakes the asker. Kai may also pick
  for any question still being decided inside the tree, from the goal's Decisions page, overriding whoever had it.
- `kith task decided "DECISION" --why WHY [--instead ALT]` records a reversible choice without asking (flow's `fyi`).
  Decisions show on the goal's **Decisions page** (a page, not a fold: no folds in the apps), one sentence and why each,
  with Undo naming the other choice. Saying nothing keeps a decision; there is no Keep button. An undo is sent to the
  deciding task, or its parent if that task has ended.
- If the addressee of an open question ends (answered, dropped, lost) the sweep re-addresses it to the nearest open
  ancestor, or Kai. A question is never left with nobody to answer it.
- **An open question whose asker is dropped is withdrawn**, not re-addressed, and its card closes (model F4: otherwise
  a Stop walked every open question up to Kai as cards for tasks that no longer exist).
- **The wake is keyed by the question**: a durable `woken` mark written with the wake, so a later sweep, a restart or a
  second answer never wakes the asker again (model: without it, a woken run that died was woken twice).
- Standing answers (flow) are later; not in this design.

### C5b. Steering, results and provenance (Orca review input, 2026-12-19)
- **Shared brief.** `kith goal new` takes a brief; every task's framed brief carries the goal brief, the decisions made
  so far and its dependencies' result lines, within the assignee's own permissions (no file or grant is copied in).
- **Redirect one part:** `kith task more T -- TEXT` continues that task's conversation; nothing else restarts. Kai does
  it through the lead ("Send back…" on a made row, section 7).
- **Retry or reassign a blocked part:** `kith task hand AGENT ... --replaces T` drops T (its subtree cascades) and
  starts the new task row-first (C2); the new brief carries T's result line and what T reported it had already done.
- **Pause a goal (owner):** no new task starts, no wakes or kicks; running tasks finish and their results wait,
  delivered on resume. The same `paused` state a person's join sets today (team T8), now with an owner reason.
- **Duplicates.** Kith keys its own effects: each notice, card, wake, task start (row-first, G4) and merge (`kith-merge`
  by exact SHA) happens once. It cannot de-duplicate what an agent does to the outside world inside a run (a send, a
  charge): a retry re-runs only the failed task, never the tree, and its brief says what already happened.
- **Results and provenance survive cleanup.** The task row keeps its result line, assignee, brief hash, ask ids, PR and
  reviewed SHA after its run, worktree and conversation are gone (ask records are forgotten after 31 days; goal rows
  are not). A released worktree never deletes its pushed branch.
- **A failed review never unblocks anything.** A dependency on a PR is done only when it is merged, and only
  `kith-merge` merges, after the reviewer's approval of that SHA and green required checks on it. A red PR stays `PR
  red`, keeps the goal from `done` and its dependants `waiting`.
- **Promotion is explicit.** A short-term agent becomes permanent only by Kai's `kith temp keep` (temp-agents); a
  worker never is. "Use this team again" (later) copies roles and instructions only: no history, memory, files,
  credentials or grants, and its first goal asks for access again.

### C6. The built-in `worker`
- `kernel/agents/worker`, shipped like `scratch`: no memory between tasks, never a Crew row. Its role is flow's worker
  rules: build the brief in your worktree; open a PR with a "How it was checked" section; ask up with a default instead
  of stopping; `decided` for reversible choices; never merge; hand children only when the brief is too big for one run.
- Engine and model per task (`-H`, `-m`), so "do the UI part with codex" is `kith task hand worker -H codex ...`.

### C7. Supervision (the sweep, extended)
Team T6 unchanged per goal (results, lost, adopt, rekick, quiet with the CAS on `progress_seq`, stuck after 2, G4),
applied to every task in the tree, plus:
- **Silent.** A task whose run is alive but whose activity (transcript or ACP updates) has not moved for 20 minutes:
  its parent is told once, with its last activity line. A move clears it. This is a notice, not a kill.
- **Ready.** Start `waiting` tasks whose dependencies are done (C3); mark `blocked` ones.
- **Re-address.** Questions whose addressee ended (C5).
- **Cascade.** A dropped task or goal ends its whole subtree: rows marked dropped in one transaction under the goal
  lock, `starting` and `waiting` rows included; then **every sweep ends every live ask of a dropped row by its name**,
  not only the asks listed when the drop committed; each worktree released per C4. A `hand` or ready-start that lands
  after the drop finds its row not `starting` and leaves it dropped (C2). An ask with no row found under a dropped
  goal is ended, never adopted.

### C8. Money and runaway guards (the only limits)
- **Budget per goal** (money guard): the goal's spend is the sum of its runs, booked with `goal` and `task` tags in the
  cost ledger (new fields; `via` alone can't say it). Inside a goal tree the goal budget replaces the per-chain US$5
  cap, which would stop a normal coding tree after one task. At 80 % the goal card says so; at 100 % new task starts
  are held and Kai gets one card: raise, or stop. Running tasks finish. Default: open line O2.
- **Runaway guards** (loop detection, not caps): G4 per goal (same agent and brief hash as an open task refused; 30
  tasks opened in one goal in an hour pauses it as stuck), the existing 8-hop ask guard stays as the depth backstop,
  and the quiet bound (2 wakes then stuck). No depth limit, no limit on parallel tasks, no approval to hand.
- **No access ceremony for the owner.** A hand inside Kai's goal raises no card. Each task runs with its assignee's own
  package and settings (coder's permissions for coder, never the lead's: no laundering either way). The only cards in a
  goal are Kai's: a question that reached the top, money, a tool approval the assignee's own settings already ask for.
- **The person a goal is for** is fixed at `goal new` and carried on every task token (`for`). v1 is owner goals only.
  An invitee's goal (later) runs every task as her, under her grants, and needs its own model (team P5's territory).

### C9. What Kai sees (designer, section 7)
The goal, never the steps: a goal card (title, lead and the faces working now, progress, what needs him, what was
made), a Decisions page with Undo, one Feed post per goal (done, or needs you; none when it opens), a Work row of kind
`goal`. Briefs, task turns, notices and quiet wakes are never shown. Host rules the card needs (designer):
- **Progress counts the lead's top-level tasks only**; child tasks roll into their parent, so the bar never goes
  backwards when a worker splits its work. A lead may set its own measure (`kith goal progress "7 of 12 screens"`).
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

Yes, a lead can hand to a short-term agent that hands to workers, and any of them uses native subagents.

| Layer | Opens | Budget | Access ceiling | Cleanup |
|---|---|---|---|---|
| Kai | goals, Stop, answers | sets the goal's budget | everything | Stop drops the tree |
| Lead (permanent or short-term) | top-level tasks | spends from the goal | its own package; runs `for` the goal's person | `done` needs every task closed; a short-term lead is archived on done (v3) |
| Task run (specialist or worker) | child tasks | spends from the same goal | its assignee's package, never wider than `for` | its subtree ends with it; worktree released per C4 |
| Child task run | its own children | same goal | same | same |
| Native subagent | nothing in Kith | inside its run's cost | its run's | ends with the turn |

- **Depth:** no number. In practice three Kith layers (lead, task, child task) plus native subagents. The 8-hop ask
  guard is the backstop against a loop, the G4 churn rule against a storm, and the goal budget against spend.
- **One budget per goal**, owned by Kai; every layer draws from it. No per-layer budgets: they would be arbitrary caps.
- **Ceiling:** every task runs for the goal's person; for Kai that is owner level with each assignee's own settings.
- **Cleanup:** top-down on Stop (cascade), bottom-up on done (a parent can't finish while a child is open).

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
  could read `kith goal show --json` and become a terminal client of the same records (open line O5).
- Borrowed from Orca: auto-release on settle with keep-open, a request id on every mutation (`--retry-request`, which
  is team G2's idempotent key), gates (our blocking question on Kai). Not borrowed: terminals as the worker surface
  (Kith runs headless; a terminal attach stays `kith --held`).

## 6. Build order (question 5: the minimum first slice)

| S | What | Builds on | Model rows |
|---|---|---|---|
| **S1 (first slice)** | Goals off rooms (`kith goal new` from a 1:1 chat or terminal, delivery to the lead lane); the tree (`kith task hand` from a task run, token scope, cascade Stop, done waits for the subtree); `--worktree` (C4); the built-in `worker` (C6). `kith team` verbs stay as aliases. CLI only | team P0-P2 (store, deliver, sweep, PR) | tree cascade, hand vs drop, done vs subtree |
| S2 | Ask up and decisions (C5), silent (C7) | S1 | ask-up delivery, re-address |
| S3 | Dependencies (C3), goal budget and ledger tags (C8) | S1 | ready-start vs drop, blocked |
| S4 | Host read API for goals (`goals`, `goal` with parts, waiting-on lines, spend, deliverables; none exists today: the owner methods are only `setRoomLead` and `teamStopGoal`, `team/api.rs:13-26`) and owner controls (Stop, Pause, answer, Send back); apps: goal card, Decisions page, Your turn, Feed goal post, Work kind `goal` | S1-S3 (team P3, never built) | pause vs delivery |
| S5 | Short-term agents as leads (temp-agents T1 + board v3), auto-archive on goal done | S1, temp-agents model | lifespan vs goal |

S1 alone gives Kai the answer to his question: say "rebuild the share sheet, split it up" to any agent in a 1:1 chat;
it opens a goal, hands coder and two workers their pieces in their own worktrees, coder hands a worker the tests, the
results come back into the chat, the PRs go to the reviewer, and the agent reports one outcome. Until S2 a worker's
question goes back as its answer (as today); until S4 the goal shows as the chat's lines and `kith goal show`.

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

Designer's biggest missing interaction, for later (after S4): **steering one part**. A "Send back…" action on a made
row (a PR, a page, a part) opens the lead's chat with that item quoted; the lead re-briefs only that part (`kith task
more`). Kai keeps talking only to the lead; no per-agent controls.

Related, out of this design's scope (from the same Orca review, `Kith-design-review.html`): onboarding, a morning
summary, repeat-on-schedule (routines exist), sharing or reusing teams across accounts.

## 8. Open decisions

- open: O1 names. Recommended `goal` and `task` (`kith goal`, `kith task`; `kith team` kept as aliases; the skill
  `kith-team` becomes `kith-tasks`). Alternative: keep `team` and `item`.
- open: O2 default goal budget. Recommended: a setting, US$20 per goal (designer v3's number), shown when the goal opens,
  Kai can set none. Alternative: none by default (team T7's rule for room goals), relying on G4 and the 8-hop guard.
- open: O3 the generic worker. Recommended: a built-in `worker` agent (C6). Alternative: `self`, a fresh conversation
  of the lead's own package (cheaper to build, but a product-lead or pm role must not write code).
- open: O4 who may open a goal. Recommended: any owner run, and Kai; each goal shows on the goal card as it opens.
  Alternative: only Kai, or an agent only after Kai's yes on a proposal card (as short-term agents).
- open: O5 flow's future. Recommended: unchanged now; later its pane may read Kith's goal records. Alternative: retire
  flow once S1-S4 ship and Kai builds Kith with Kith goals.
- open: O6 worktree default. Recommended: on for coder and worker in a git project, off otherwise, `--no-worktree` to
  skip. Alternative: always explicit.
- open: O7 the first slice's end point. Recommended: S1 as in section 6 (CLI; the goal shows as chat lines), then S4's
  card. Alternative (the Orca review's slice): goal -> proposed team -> live Work card -> verified result, which pulls
  the proposal card and the host read API for goals (S4) into the first slice and delays the tree.

## 9. Verified

model: `files/kith/designs/2026-12-19-multi-agent-cowork/model/Tree.tla` (architect's design folder; `results.md`
there) · TLC 2.19 (tla2tools v1.7.4) · 1 goal, lead + 3 tasks (L->t1->t3, L->t2), depth 2, t2 after t1, 2 questions
(t3 up to t1, t1 up to the lead), at most 1 Stop (goal or any task), 1 host restart, 1 process death, each chosen at
Init · 2026-12-19. Checks the design, not code. Only the new parts: delivery once, quiet and stuck are team agents'
model (`verification/team/Team.tla`).

The design with F1-F4 folded in (`fix-2q.cfg`) passes every property in one run of **169,770 states**; I re-ran it
myself and got the same count, and re-ran the draft's order (`design-P1.cfg`): P1 fails at 118 states.

| Property (note's words) | Draft order | Fixed design | Broken variant fails? |
|---|---|---|---|
| P1 No orphan: no live ask under a dropped task or goal at rest (C7 cascade) | **fail**, 118 (hand vs Stop), 514 (ready-start vs Stop) | pass | yes: blind `starting -> open`, 126 |
| P2 No adopt into a dead tree (C7) | **fail**, 118 | pass | yes: adopt without the check, 185 |
| P3 Done only when the subtree is closed (C2) | **fail**, 34 (done during an in-flight hand) | pass | yes: top-level only, 264; rows only, 125 |
| Never two runs of one hand (C2) | **fail**, 95 (restart between ask and row, hand retried) | pass | yes: no live-ask-by-name check, 492 |
| P4 A waiting task never waits for ever (C3 blocked) | pass | pass | yes: no blocked rule, 88 |
| P5a No question left with nobody to answer (C5 re-address) | pass | pass | yes: no re-address, 591 |
| P5b An answered asker is woken exactly once (C5 keyed wake) | pass | pass | yes: wake not keyed, 755 |
| P5c No card for a dropped asker (C5 withdraw) | **fail**, 373 (no rule) | pass | (same run) |

Found and folded in: **F1** row first, then the ask, with a `starting` state and a CAS to `open` (C2); **F2** the
ready-start uses the same order (C3); **F3** done waits for every row and every live ask in the tree (C2); **F4**
withdraw questions of a dropped asker, and key the wake (C5). Seven reachability witnesses (quiet after Stop + restart +
death, done after a depth-2 tree, a question passed up to Kai waking its asker, blocked, re-address, restart adopt,
pending cascade end) each fail as expected, so the properties are not vacuous.

Not modeled: delivery once, quiet/stuck, rekick, G4 storms, budget hold, the 8-hop guard, worktrees and their
release, PR states ("done" here is answered), silent notices, decisions and undo; `more` and re-hand (same order, not
run); `--replaces` and the owner's Pause (C5b, added after the run: compositions of modeled steps, to be run before
S2/S4); depth over 2, more than one Stop, death or restart, more than one goal, dependencies across subtrees; an ask
runtime that fails to start a process. Team agents' own T3 (ask then row, adopt) is unchanged for room items, where
nothing hands under an item; it should move to row-first when room goals become goals (S1).
