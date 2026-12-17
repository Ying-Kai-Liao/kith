# Team agents: a lead and its agents work a goal in a room

architect, 2026-12-08, for main (Kai: "ok start working on team agents", after "how is the room chat going? like the
expected pm flow"). Read at origin/main 45b503eb9. Supersedes the draft in PR #1233 (the former `docs/plans/team-agents.md`, 11-26,
never reviewed in full; review notes at decisions.md L1856). That draft solved one case, approved PRs that stall; this
design covers it as one kind of item (P2) and drops the reviewer-run sweep, the 24-PR adoption and the new `lead` agent.

**Status: AGREED by Kai on 2026-12-08** ("ok start working on team agents"), with the defaults of Q1-Q3 in section 7 as the decisions: product-lead leads the Kith build room and pm leads client rooms (no new agent), only Kai starts a goal by a message in the room, rooms with people pause their goals until P5. Model `verification/team/Team.tla` (see "Verified"; skill `.claude/skills/team-agents/SKILL.md`).

## 0. In one paragraph

A team is an owner's group room with a **lead** set on it. A **goal** is a thread of that room, bound to a host row.
The lead hands each piece of work to a member as an **item**: a host row that points at an ordinary `kith ask --bg`
(the ask stays the job record, decisions.md 2026-11-07). The host, not the lead, watches the items and puts each
result into the goal thread as a short outcome notice, then starts the lead's next turn. A level-triggered host sweep
re-reads every open goal: it delivers what wasn't delivered, ends items whose run died, and wakes a lead that went
quiet. Two quiet wakes with no progress turn the goal **stuck**, and Kai is told once. Kai sees the goal thread, a
goal card with outcomes and "your turn", a Work row and one Feed post per goal. He never sees an agent's steps. v1
is owner-only rooms. Rooms with people come later (P5), on top of the room-helpers work.

```mermaid
flowchart LR
  K["Kai: message in the room"] --> L1["lead's room turn"]
  L1 -->|"kith team goal"| H[("host: team_goals, team_items")]
  L2["lead turn in the goal thread"] -->|"kith team hand coder 'Login fix'"| H
  H -->|"kith ask --bg coder --as team-g-i"| C["coder: own conversation, worktree, PR"]
  C -->|"ask settles (answered / lost / capped)"| A[("ask record: Python today, core later")]
  S["host team sweep (no model)"] -->|"reads"| A
  S -->|"reads PR state (P2)"| GH["GitHub"]
  S -->|"outcome notice + kick, once per result"| T["goal thread"]
  T --> L2
  L2 -->|"kith team done 'outcome'"| H
  H --> UI["goal card, Work row, Feed post"]
```

## 1. What exists today (read this call)

| Fact | Where |
|---|---|
| A group room is a Group bot row; its members are agent bots and the owner's active outside bots; people sit in `room_people` stays | chat/group.rs:231-264, store/room_people.rs |
| A room thread is a topic, and a thread lane gives a turn only that thread | store/room_topics.rs:21-45, group.rs:19-20 |
| With nobody in the room and no mention, every member answers; a reply's @-mentions queue more members | group.rs:901-910, :536-548 |
| One person message buys 10 agent turns (max 100), a member turn times out at 600 s, a conversation ends after 24 h idle or when a newer message moves the lane's epoch | group.rs:43-49, :497, :365 |
| An owner-level group-room turn gets no run token (`owner_may_ask` is only for the agent's own 1:1) | serve/host/src/agent/bot/hq.rs:163-165, :729-735 |
| No agent tool posts into a room outside its turn; a room turn speaks by its final text | agent/bot/turn.rs:490-520 |
| Host notices go into a bot's lane as one merged turn (card resumes), group lanes included (`left_room`) | cards/resume.rs:757-800, :744 |
| An entry with no `origin_gen` is hidden from every person; a room turn's lines take the gen the turn started in | chat/room_turn.rs:7-17, hub.rs:580-592 |
| Live asks are the Python `kith-ask`; the core asks module is not registered for cutover, and the core wake gate is shut on purpose (Kai deferred, 2026-11-30) | kith-ask:1167-1202, core/runtime/src/cutover/mod.rs:236-243, cutover/modules/wake.rs:79-80 |
| A `--bg` answer wakes the asker only when no writer holds its session, else it waits for `--wait` | kith-ask:437-474 |
| `kith ask --bg AGENT -c --as NAME`: a named conversation, continued by name; `--end`, `delegations --json`, `--wait ID` | kith-ask:7-57 |
| An ask chain is capped at US$5 by default (a money guard, kept) | kith-ask:27 |
| Work rows are topics with `stops[]`, `ask` (an open owner card, or the agent's last line ending in "?"), 3-day freshness | api/work.rs:44-146 |
| `progress` block = outcomes counted, never steps; no step lists (the Plan card was dropped) | docs/plans/dynamic-ui.md:39-40, :195; docs/design/DESIGN.md:538, :651, :663 |
| Follow-ups are never set from a group room | followups/source.rs:58-60 |
| No goal, work-item or claim record exists in host or core | the host dropped an old `work_items` table (store/schema.rs:307) |

## 2. Candidates

- **A. Room conversation as the control path.** The lead @-mentions members, and their replies chain. This already
  works for short talk. It fails for work: a member turn is cut at 600 s, the budget is 10 turns, a newer message from
  Kai ends the conversation, and a late reply wakes nobody. There is no record of who owes what, so nothing can sweep it.
  Rejected as the control path. It stays the way to talk.
- **B. A core goal table beside `asks`, with settle and wake in one core transaction.** This is the long-term home.
  But it needs the asks and wake cutovers, which Kai deferred on 11-30. Also, the room, the thread, the lane's single
  writer and every screen live in the host. Rejected for now.
- **C. Host-owned goals and items; items are plain `kith ask --bg`; the host delivers and sweeps (recommended).** The host
  already owns rooms, threads, lanes, cards, Work and Feed, and it is the judge for anything that grants (follow-ups
  precedent). It talks to asks only through the `kith ask` CLI (`--bg`, `delegations --json`, `--wait`, `--end`), so the
  same code works when asks move to the core.

## 3. The rules

### T1. What a team is
- A team is a group room whose config names a **lead**, one of its member agents. `BotConfig.lead: Option<String>`.
  Only the owner sets it (room info, `kith room lead ROOM AGENT`). A room without a lead behaves exactly as today.
- Members are the room's other agent members. Outside bots stay talkers. They never get items or team verbs.
- No new agent. The lead is a seat, not a role: the lead's role gets the kernel skill `kith-team` (how to lead, the
  verbs). Which agent leads which room is Kai's choice (Q1).

### T2. Goal
- A goal is one thread of the room, bound to one `team_goals` row. Only the lead's turn opens one, with
  `kith team goal "TITLE"`. The goal's thread is the thread of the message that turn answers (the token's trigger,
  fixed at mint). Kai can also start one from the app ("Make a goal" on a message, P3).
- States: `open`, `stuck`, `done`, `dropped`. Only the host writes them.
  - `done` comes only from the lead (`kith team done "OUTCOME"`). It is refused while an item is open or a result is
    not yet delivered (the model let a finished goal drop an answered result).
  - `dropped` comes only from Kai (Stop), and it ends every open item (`kith ask --end`).
  - `stuck` comes only from the sweep (T6). Kai's next message in the thread, or an answered card, puts it back to `open`.
```mermaid
stateDiagram-v2
  [*] --> open: lead runs kith team goal
  open --> stuck: 2 quiet wakes, no progress
  stuck --> open: Kai writes, a card is answered, a result arrives
  open --> paused: a person joins the room (v1)
  stuck --> paused: a person joins the room
  paused --> open: the room is owner-only again
  open --> done: lead runs kith team done (no item open)
  open --> dropped: Kai stops it (items ended)
  stuck --> dropped: Kai stops it
  paused --> dropped: Kai stops it
```
- In a goal thread, a message from Kai with no @-mention goes to the lead only (`responders` gains this case). An
  @-mention still talks to that member, as today.

### T3. Items: how the lead hands work out
- The lead runs `kith team hand MEMBER "TITLE" -- BRIEF`. This is a run-socket call. The host takes goal, lead and room
  from the token, never from the request. It checks MEMBER is a current agent member, then runs
  `kith ask --bg MEMBER -c --as team-<goal>-<item> -- <framed brief>` from its own environment. The env is
  `KITH_AGENT=<lead>`, with no session, so no hand-over wake goes anywhere: the host alone delivers (T5). It then records
  the ask id on the item row, and the row and the id are written in one store transaction after the ask is started. A crash
  in between leaves an ask with no row. The sweep adopts it by its `--as` name (T6.4), so nothing is lost.
- A goal may name a project (`kith team goal "TITLE" -p PROJECT`, else the room's). Every item ask then carries `-p`.
  The host reads an answer without consuming it: the lead's turn gets the full text in its prompt, and the notice
  gets one line. For a `--bg` ask, `kith ask --wait ID` prints the answer again on every call (kith-ask:14-17). The host
  calls it only for asks that `delegations --json` already shows as settled, so it never blocks on a running item.
- `kith team ask-kai "QUESTION"` posts the lead's question as a line and marks the goal `waiting on Kai` until Kai's
  next line in the thread. A goal in that state is never quiet (T6.3). It is shown as your turn.
- `kith team more ITEM -- TEXT` continues the same member conversation as a new ask, and the item keeps a list of
  its asks. `kith team track ITEM --pr OWNER/REPO#N` attaches a PR (P2). `kith team drop ITEM` ends it.
  `kith team show` gives the lead the goal as data: items, the state of each, result lines, and Kai's unanswered
  lines. The lead therefore doesn't need to re-read the thread.
- Members never get team verbs. Their runs are ordinary owner asks in their own folder or project, with their own
  permissions (no permission laundering). They don't post into the room.
- **Who owns what to done.** The member owns its answer: the ask settles when its turn ends, and no agent marks it.
  The lead owns the item's acceptance and the goal's `done`. The reviewer owns a merge (`kith-merge`, M1-M5,
  unchanged), and the lead never merges. Kai owns cards, `dropped`, and the goal's start in rooms with people (P5).

### T4. Item state is derived, never stored
- The state comes from the ask record plus host facts: `working` (open, its run alive), `needs you` (parked on a card, or
  `capped`), `answered`, `lost` (open, its run gone), `ended`. With P2: `PR open`, `PR merged`, `PR closed`, `PR red`.
- The item row stores only what the host alone writes: title, member, ask ids, the delivered marks, the result line,
  and the PR ref and its last seen head and state.

### T5. Delivery: how a result reaches the lead (one writer)
- A result is (item, ask, kind), with kind `answered`, `lost`, `capped`, `pr-merged`, `pr-closed`, `pr-red@<head>` or
  `pr-stalled@<head>`. The host delivers each result once. In one store transaction it adds a Notice entry to the goal
  thread and sets the item's delivered mark. The notice is one outcome line ("coder finished Login fix · PR #12"),
  with `data.team = {goal, item, ask, cause}` and no `origin_gen`, so no person is ever shown it (room_turn.rs:15-17).
- Then the host kicks the lead's actor on the goal-thread lane with every undelivered notice, as one merged turn,
  the same door card resumes use (resume.rs:757). The actor's queue is the lane's single writer. Kai's messages and
  team kicks merge there, and no second process ever resumes the lead's session.
- **The kick is level-triggered.** The sweep kicks the lane again when it is idle and holds a team notice, or a line
  from Kai, newer than the lead's last turn start. Kai's line is part of this rule (model F2): without it, a host
  restart between Kai's message and the lead's turn left his message unanswered for good, because an unseen line
  also keeps the goal from ever counting as quiet. A host restart between the notice and the kick therefore loses nothing. A kick that
  finds a turn running is merged into the next one.
- The lead's reply in a team turn is a room line, as any turn's. Its @-mentions start nothing (team turns don't chain;
  handing work is `kith team hand`).

### T6. The sweep (host, no model turn)
Runs every 2 minutes and right after any team write or ask settle the host sees. It runs per goal, under the goal's lock.
1. **Results.** Read the item asks (`kith ask delegations --json`, one call per pass). Deliver every settled ask not
   yet delivered (T5). An open ask whose recorded process is gone (start time checked) is ended (`--end`) and
   delivered as `lost`.
2. **PRs (P2).** For each tracked PR, at most one `gh pr view` per PR per 10 minutes. Merged or closed: deliver.
   Red checks: deliver once per head. Head and checks unchanged for 6 h: deliver `pr-stalled` once per head.
3. **Quiet.** A goal is quiet when it is `open` and all of these hold: no open item, no PR in flight, no undelivered
   result, no team notice the lead hasn't seen, the lane idle (no queued or running turn, no open room conversation),
   no open card from a goal run, no open `ask-kai` question, and no line from Kai newer than the lead's last turn.
   A quiet goal is owed one wake: a
   Notice with cause `quiet:<n>` ("Nothing is running on this goal. Finish it, hand out the next item, or ask Kai."),
   and a kick.
4. **Progress resets the count.** Each item opened or settled, each delivery, each line from Kai, each answered card and
   the lead's `done` bumps `progress_seq` and sets `quiet_n = 0`. Kai's lines are written by the room-post path, not
   the team code. So the quiet wake is a compare-and-set on the pair (`progress_seq`, the newest entry seq in the goal
   thread): the sweep reads both at the start of its pass and commits the wake only if neither moved, under the goal
   lock that every team write takes. Otherwise it skips this pass. The commit also requires the goal to still be `open`.
   Kai's Stop and a person's join or leave change the goal's state under the same goal lock (model F1: without both,
   a pass that read "quiet" before a Stop turned the dropped goal `stuck`, and one that read it before a join posted
   a quiet wake with the person in the room).
5. **Stuck.** When `quiet_n` reaches 2 with no progress in between, the goal turns `stuck`. The host posts one Notice
   ("Stuck: the lead stopped without finishing") and marks the goal's Work row and Feed post as your turn. It sends no
   more wakes until progress.
6. **Adopt.** An open ask named `team-<goal>-<item>` that has no item row gets its row (the T3 crash window).

### T7. Runaway-loop guards (the only limits; no spend cap on Kai's goals)
- G1 (quiet bound): at most 2 quiet wakes per stretch without progress, then `stuck` (T6.5).
- G2 (once per result): every delivery and every wake has an idempotent key (item, ask, kind, head), recorded in the
  same transaction as its notice.
- G3 (no recursion): only the goal's lead, in that goal's thread, can open items. A member's own asks keep today's
  chain rules (8 hops, the US$5 chain cap with its card, which is a money guard and stays).
- G4 (churn tripwire): refuse a `hand` whose (member, brief hash) equals an open item of the goal. If 30 items are
  opened in one goal within an hour, pause the goal as `stuck` with the reason "opened 30 items in an hour". That is
  loop detection, not a budget.
- Spend is shown per goal, never capped for the owner. It is the sum of the item asks' `cost` from their records plus the
  lead's turns on the goal lane. It is not taken from `KITH_VIA`, because `kith ask` sets its own via (decisions.md
  2026-12-07, room helpers).

### T8. Safety
- **Run tokens.** A lead turn in a goal thread of an owner-only room gets an owner token with
  `team = {goal, room, thread}`. The host sets this at mint from its own rows, like `owner_channel` in #1845. Every team
  verb needs `identity.team` and `identity.agent == goal.lead`. No other token carries it: no member run, no guest or
  room-person token, no `issueAskToken`, and no nested launch (the nested launch drops it, as today).
  `kith team goal` takes `identity.team = {room, thread: none}` on a main-lane turn of a room with a lead.
- **Rooms with people (v1: none).** The team token is minted only when the room has no open stay. The check is made
  under the membership lock at the lead turn's start, and again at every delivery and every `hand`, under the same lock
  `commit_room_post` takes. When a person joins a room with open goals, those goals go `paused` (a fifth state, host).
  Items keep running to their own end. Nothing is delivered and no item is opened until the room is owner-only again,
  or P5 lands. Team notices carry no gen and the lead's lines take the turn's start gen, so a joiner is never shown
  team text (room_turn.rs R2 already keeps owner-level turns from reading what was written while she was in).
- **Thread writers.** Three kinds of conversation, one writer each: the goal lane (the host actor's queue), each
  item's member conversation (`kith ask` and its claims, as today), and Kai's own chats. Nothing in this design runs
  `--resume` on another's session.
- **Revoke.** v1 has no guest in a team. Removing an agent from the room ends its open items (`--end`) and delivers them
  as `ended`. Deleting the room drops its goals.

## 4. What Kai sees (designer draws, from these rules)
- **Goal thread** (iOS room thread, Mac thread pane): Kai's message, the lead's lines, and one outcome notice per
  result. At the top sits a host-built **goal card**: the title, the lead's face with the members' faces, a `progress`
  block ("3 of 5 done", counting items), then rows only for what needs Kai (an item's card, a capped item, stuck) and
  what was made (PR merged with its link, a file, a page). Items in progress are only counted ("2 in progress"), never
  listed as steps. Actions: Stop goal (ends items, asks first), and Reopen when stuck.
- **Room main lane:** one line per goal ("Goal: Login flow · 3 of 5 done") that opens the thread.
- **Work page:** a goal is a topic row of kind `goal`. It shows the title, the faces, "3 of 5", and Your turn when the
  goal is stuck or an item needs Kai. Done goals sort like finished topics.
- **Feed:** one post per goal, folded (`goal:<id>`) and written by the host. It is posted when the goal ends `done`
  (the outcome) and when it needs Kai (stuck, or an item on a card), never for progress.
- **Not shown anywhere:** item briefs, the member's turns, quiet wakes (they are notices of cause `quiet:*` and
  collapse into "Lead was reminded" at most), and token or ask ids.
- Screens to draw: goal card (thread top), the goal line in the main lane, the Work row kind `goal`, the Feed goal post,
  the room info "Lead" row, and the "Make a goal" message action (P3).

## 5. Packages (build order)

| P | What | Files (main) | Must stay true | Designer |
|---|---|---|---|---|
| P0 | Store + verbs + delivery. Migration `team_goals` and `team_items`. `BotConfig.lead` with an owner-only setter (CLI). Team token at mint (owner-only room, room has a lead, the agent is the lead, a thread bound to an open goal, or the main lane for `goal`). Run-socket methods `teamGoal`, `teamHand`, `teamMore`, `teamDrop`, `teamDone`, `teamAskKai`, `teamShow`. The kernel CLI `kith team ...` through `kernel permit` (as `feed-post`). T5 delivery and kick. Goal-thread responders. Kernel skill `kith-team`. | serve/host/src/team/ (new: mod, store, deliver, verbs), store/schema.rs, chat/group.rs (responders, lead), agent/bot/hq.rs (mint), runauth.rs (methods), core/kernel/src/permit/ (client), kernel/skills/kith-team | T3 tokens only; T5 once per result, durable notice before kick; no `origin_gen` on notices; one writer per lane; nothing in rooms with people | no |
| P1 | Sweep: T6.1, T6.3-6, G1, G4, `lost`, the `paused` state on a join. | team/sweep.rs, team/mod.rs, chat/room_people.rs (join hook) | quiet wake is a CAS on progress_seq; stuck after 2; never stuck while an item is open | no |
| P2 | PR items: `track`, T6.2, the PR results. The old PR-stall case of #1233 lands here: the lead routes by reason (the #1233 table, minus "the sweep adopts PRs"). | team/pr.rs | one `gh` read per PR per 10 min; delivery once per head; the lead never merges | no |
| P3 | Apps: goal card, main-lane goal line, Work kind `goal`, Feed goal post, room info Lead row, Make a goal. Host reads `teamGoals` and the goal on `workItems` and `history`. | api/work.rs, feed/, apps/ios, apps/desktop | outcomes only (DESIGN.md:538, :651), Your turn derived, owner-only methods | **yes** |
| P4 | Lead roles: builder adds the lead procedure to the roles Kai picks (Q1) and the room setups (Kith build room, client rooms). | agents' role repos | lead never merges, never answers a card | no |
| P5 | Rooms with people: lead turns at room level; items only through the room-helpers owner-level grant (decisions.md 2026-12-07); a goal from a person's message starts only after Kai's card; results go to Kai, and the room sees host-written titles and states. Extends `verification/team/Team.tla` with join, leave and revoke, and the rooms models. | team/, chat/room_*, room helpers | invitee-access 39-46, run-tokens, revoke-access hold; nothing owner-level reaches a person's view | **yes** |

P0 alone is useful. Kai says "make the login flow" in the Kith room. The lead opens a goal and hands coder and designer
an item each. Their results arrive in the thread and start the lead's next turn, and the lead closes the goal. With no
sweep yet, a lead that goes quiet stalls until Kai writes, as today.

## 6. Settled here (not for Kai)
- The control path is records and the host, not room mentions (A rejected).
- Store: host serve.db now. A move into the core comes with the asks cutover, as a separate design; it is not a blocker.
- Items are `kith ask --bg`. There is no new claim row: an ask is the job record (2026-11-07).
- The quiet bound is 2. There is no spend cap on owner goals. The money guard stays the existing ask chain cap.
- Merge authority is unchanged (reviewer, `kith-merge`). PR #1233 is superseded: this doc replaces
  its draft, and the manager closes #1233 once this merges.

## 7. Open questions for Kai
1. **Who leads.** Default: product-lead leads the Kith build room (it already briefs coder, designer and lab), and pm
   leads client rooms. Alternative: a new `lead` agent.
2. **Who starts a goal.** Default: only Kai, by a message in the room. Alternative: also the lead on its own (from its
   backlog or a schedule), each goal shown to Kai as it starts.
3. **Rooms with people (P5).** Default: Kai approves each goal; owner-level results go to Kai only, and the room sees
   titles and states. This also answers the open room-helpers question (2026-12-07). Alternative: results go into the
   room.

## Verified          model: verification/team/Team.tla · TLC v1.7.4 · 2 items, 1 goal, Kai lines <= 2, Stop/join/restart <= 1 · 2026-12-08
Design with F1 and F2 fixed (`base.cfg`): every property passes in one run of 77,177 states. I re-ran it myself and got
the same count. Run it with `verification/team/run.sh`; `run.sh --show VARIANT PROPERTY` prints a counterexample.

| Property (note's words) | Result | Broken variant fails? |
|---|---|---|
| Each result reaches the lead once (T5) | pass | yes: mark then post (restart in between) loses it, 183,089 st.; post then mark posts twice, 652 st. |
| Never silently idle: at rest the goal is done, dropped, stuck or paused (T6) | pass | yes: no rekick, 4,607 st. |
| At most 2 quiet wakes with no progress (G1) | pass | yes: no bound, 15,330 st. |
| Never stuck while an item works (T6.4 CAS) | pass | yes: no CAS, 48,713 st. |
| One lead turn at a time on the lane (T5) | pass (by construction: actor queue) | none; thread-writers covers the code |
| No item after done or dropped; Stop ends items (T2) | pass | yes: Stop keeps asks, 26 st. |
| Nothing delivered, handed or run while a person is in the room (T8) | pass | yes: check, then post, 642 st. |
| A stuck goal has every wake seen (extra) | pass | yes: quiet test ignoring unseen notices, 11,019 st. |

Found, and folded in above:
- **F1.** The CAS missed Stop and a join. A stale "quiet" committed after a Stop, so the dropped goal turned stuck
  (20,933 st.). After a join it posted with the person in the room (205 st.). Fix: Stop, join and leave take the
  goal lock, and the commit requires `open` (T6.4).
- **F2.** The rekick ignored Kai's line, so a restart after Kai wrote left him unanswered for good (5,534 st.). Fix:
  the rekick covers Kai's unseen line (T5).
- **Done.** `done` with an undelivered result dropped that result, so `done` now waits for delivery (T2).

Not modeled: the gap between the ask and the item row, and the sweep's adopt (T6.6); `more`, `drop`, `track` and PRs;
cards and `capped`; the G2-G4 keys; run tokens and the real membership lock (modeled as atomic steps); several goals;
room deletion; member removal. P5 (rooms with people) needs its own model with join, leave and revoke.
