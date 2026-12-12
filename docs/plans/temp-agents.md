# Plan: temporary agents

Status: **proposed design, not agreed.** No code. The open lines in section 10 are Kai's to decide when building starts.
Refreshed 2026-12-10 against origin/main d00476f44 (written 2026-12-03 at 3370617d3); cited code re-checked, design unchanged.
Inputs: Kai's words (below), main's proposal of 2026-12-03, `docs/plans/team-agents.md` (agreed 2026-12-08), `docs/plans/one-bot-model.md` (C1, `kith scratch keep`),
`docs/plans/dynamic-ui.md` (project pages, approved 2026-12-02), PR #1537 (the "Needs you" ring and sheet, option C),
the access code (`core/kernel/src/access/rules.rs` `may`, `serve/host/src/api/roles.rs` `may_use` / `granted_agents`,
`kernel/bin/kith-auth`), the cost ledger (`kith cost`, Rust `core/kernel/src/cost/`; the Python `kith-cost` is retired), `kernel/bin/kith-new`, `kernel/bin/kith-scratch`.

## Kai's words

2026-12-03: "Now i am thinking maybe I can make you an agent, but the one thats for one time? like a name like ios app
rebuild agent, which is a temp agent? and could eb reserved or deleted?" Then: "start the temp agent design".

## Visuals

The designer's board: https://claude.ai/artifact/8p87gNhSZJNvEvJbCzfvqX (drawn 2026-12-03, private, not built): create, working
project page, done with Keep / Delete / Make permanent, archived list, reopen. The designer's two opens are in section 10
(learnings on the timeout default, owner-only creation).

## 1. The idea

A **temp agent** is an agent made for one goal: a name ("ios-app-rebuild"), a one-line goal, the tools and agents it
may use, and its own memory. An agent is a folder, so a temp agent is **a folder with a lifespan**. It is not a new
kind of thing in the kernel: it is a normal agent plus a small record that says "this one ends".

Not the same as:
- **`scratch`** (built-in, `kernel/agents/scratch`): quick chats, no memory between them, never a project. Scratch
  answers "I have a question". A temp agent answers "I have a goal that takes days".
- **Flow managers**: temp agents in all but name (one task, workers, PRs to a reviewer), but they live in the flow
  plugin, not in Kith's agent list or Work. Reference only; this plan changes nothing there. Their notes could later
  become temp agents (note only; nothing migrates).
- **A permanent agent** (coder, designer, ...): keeps its role and memory forever and serves many projects.

Team agents (`docs/plans/team-agents.md`, agreed by Kai 2026-12-08) is a separate, agreed design. It covers a **lead**
(an existing agent: product-lead for the Kith build room, pm for client rooms; no new agent) working a **goal** in an
owner's room, handing **items** (`kith ask --bg`) to existing member agents, with host-side delivery and a sweep. It makes
no agents and has no lifespan. A temp agent would add what it lacks: a *member with a lifespan* (made for one goal,
archived or deleted when done, with its own budget and Keep / Delete card). The two compose (a temp agent could be a
member or a lead) but neither needs the other. Nothing here is built.

## 2. Lifecycle

States: `creating`, `working`, `done`, `archived`, `deleting`, `deleted` (a tombstone stays, section 3).

| From | To | Trigger | What happens |
|---|---|---|---|
| (none) | creating, then working | `kith temp new` | Record written first as `creating` (a crash leaves a marked agent, never one that looks permanent); folder made; project section on Work |
| working | done | the agent or Kai: `kith temp finish` | Learnings offered to a permanent agent; a Keep / Delete ask is raised. A `done` agent starts no new schedules |
| done | archived | Kai answers Keep, or the timeout default | Launch refuses it; schedules paused; grant rows kept; agent leaves the list; Work section closes |
| done | deleting, deleted | Kai answers Delete (confirm step) | See section 5 |
| working | archived / deleting | Kai, any time, the same verbs | A run still going is stopped first |
| archived | working | `kith temp reopen` | Access the creator no longer has is removed; schedules stay paused until asked |
| archived | deleting, deleted | `kith temp delete` | As above |
| done / archived | permanent | `kith temp keep` | Removes the lifespan; the counterpart of `kith scratch keep` |

A reopened agent is `working` again; the record keeps `reopened_at` and a count.

Edges:
- **Done but Kai never answers.** The ask is a normal card (Needs you ring). A core tick applies the default after 7 days
  (one reminder at 3), re-checking in its own transaction that the state is still `done`: **archive**. Delete is never a
  default.
- **Deleted while a run or PR is open.** Delete refuses while anything runs, using the same busy test as
  `kith rename` (`busy()` in `core/runtime/src/authority/agents.rs:519`; the verb is in `core/kernel/src/rename/`) (live claim, warm process, open door, running scheduled job). `--stop` stops them first, including warm
  processes, which hold no claim row. To close the window of a run that already passed its check, delete sets `deleting`
  in one transaction and the claim transaction checks for it. Open PRs are not touched; delete lists them.
- **Delete pressed twice.** The record is kept as a tombstone (`deleted`, id, name, time), so the second call answers
  "already deleted" (exit 0) and a typo still says "no such agent". A half-finished delete (`deleting`) resumes at
  startup, like rename's `moving` repair.
- **Reopen while working.** No-op, exit 0.
- **Two temp agents, same name.** A working, done or archived temp agent holds its name, so `new` fails "exists". A
  deleted name is free again once cleared (open decision 7). The budget counts from `created_at`, so a reused name
  starts at zero.

## 3. Where it lives

Same layout as every agent: `agents/<name>/` with `role/`, `memory/`, `data/`, `files/`. No new folder shape.

**The record lives in the authority, not a new table.** The core has no agents table; an agent exists because its folder
does (`kernel/bin/kith-pkg` `installed()`), and everything stored under its name is in the authority's maps (`members`,
`grants` for `agent` and `agent@person`, `agent_access`, `env`, `room_grants`, `agent_groups`, `agent_renames`;
`core/runtime/src/authority/agents.rs`; `clear_leftovers` and `agent_renames` are still there at 2026-12-10). The temp record joins them so archive, delete and revoke change it in the
same transaction as the grant rows: `state`, `id` (never reused), `creator` (a person, stored under her first id or
resolved on read, since a person rename does not rewrite it), `created_by_agent`, `budget_micro_usd`, `end_default`,
`created_at`, `finished_at`, `archived_at`, `reopened_at`, `spent_micro_usd` (a running total, see section 7).
`agent.md` keeps only `lifespan: temp` and the goal: cheap for `kith-pkg list`, and it travels with the role repo.

Both readers must see the record: the Rust `may` and the Python `kith-auth` (still in `kernel/bin`, with `may` and `granted`),
which still answers where the authority is not switched. Where it is not switched, `kith temp` refuses, as `kith rename` does. Core state is per Mac: an agent
archived on one Mac is still working on another until archived there too (the CLI output says so).

**Archive and the tools that walk agents.** Each walker reads the disk its own way, so each gets a rule:
`kith ls` (via `kith-pkg list`) and the host's agent list hide `archived` unless `--all`; `kith-memory lives()` skips
archived unless `--archived`; `kith-state dump` (backup) per section 5; schedules are paused on archive; and **the
launch refuses an archived or deleting agent**. The launch is the one point every run passes, owner runs included
(`may` in `access/rules.rs` returns early for the owner, so a check there would miss them).

Renames: a temp agent can be renamed; the record joins the `agents.rename` transaction. `kith-new` refuses the name
`temp` (as it does `kith` and `rename`), and `temp` joins `SUBCOMMANDS` in `bin/kith`.

## 4. CLI-first verbs

New group `kith temp` ("job" already means a scheduled job). `kith new` has no Rust version (`kernel/bin/kith-new` is still a script), so the core either ports it or calls it, writing the `creating` record first.

| Verb | Does |
|---|---|
| `kith temp new <name> "<goal>" [--budget USD] [--tools a,b] [--agents x,y] [--end archive\|delete] [--json]` | The same scaffolding as `kith new --instructions` plus the record and the Work section |
| `kith temp finish <name>` | working to done: offer learnings, raise the Keep / Delete card |
| `kith temp archive <name>` | to archived (also the Keep answer) |
| `kith temp reopen <name>` | archived to working. Not `wake`: `kith wake` is the wake queue (`bin/kith`) |
| `kith temp keep <name>` | becomes a permanent agent |
| `kith temp delete <name> [--stop] [--yes]` | irreversible; without `--yes` prints what goes and what stays, asks to type the name |
| `kith temp ls [--all] [--json]` | temp agents, state, spend of budget |

`kith new` and `kith scratch keep` stay as they are (both make permanent agents). `kith scratch keep --temp` could come
later; not in scope.

**Learnings.** `finish` asks the agent for the notes worth keeping and puts one card per batch to the person. On a yes
the **permanent agent's own run** writes them (an agent's rules let it edit only its own memory). Notes from an
invitee's temp agent keep their source and are never filed as the owner's facts.

## 5. What archive keeps, what delete removes

**Archive keeps:** folder (role, memory, data, files), record, grant rows, threads, cost history, the Work section
(closed). It runs nothing.

**Delete** reuses rename's list of what is keyed by the agent's name (`clear_leftovers`, `agents.rs`; plus `sched_*`,
`conversations`, `cards`, `doors`, `wake_sessions`, `waiters`, `asks`), and also: `settings.json` `agents.<name>`
(limit, permission mode, account pin); the host bot row and its chats (today `apply_hq_agents` only hides a gone
agent's bot and shows it again when the name returns, so a reused name would inherit the old chats); thread summaries
and recall index rows; the folder. It is **irreversible and says so**: the confirm step shows folder size, notes, open
PRs and asks the person to type the name.
**Delete leaves:** PRs, docs and decisions in the repo; the cost ledger rows (cost history stays true); the tombstone.

**Backup.** The nightly `kith backup --yes` makes a private GitHub repo `kith-agent-<name>` for every agent that is not
built in (`kith-state` `pieces()`, `kith-pkg share`). One repo per temp agent would reverse the settled "no repo or
GitHub backup per experiment" (`docs/plans/one-bot-model.md`). So **temp agents are treated like built-ins in
`pieces()`: no repo of their own** (open decision 5). Their `memory/` and `data/` still sit in the shared agents repo,
so a deleted agent's memory **stays in that repo's git history, here and on GitHub**; the confirm text says so.
`files/` is never backed up (agents `.gitignore`), so archive does not protect files either, and says so.
Wanting a backup repo for one temp agent is `kith temp keep`.

## 6. Access

Rule: **a temp agent never gets more than its creator allowed.** Checked live on every run, not only at `new`.

- **Every run of an invitee's temp agent is for its creator.** Without a person set, a run acts as the owner
  (`acting()`, `access/rules.rs`), so a schedule, a `kith ask` or a wake of her agent would run with owner rights on a
  package she wrote. The launch (`launch/plan.rs`) forces the run to the creator from the record and checks, the way
  `bot_may` checks a bot's owner. A revoked creator already beats every row (rules.rs), so her temp agents refuse to
  run; **no archive on revoke**, because undo must restore exactly what she had and `revoke_person` keeps all rows.
  Person removal (not revoke) is in open decision 4.
- **The ceiling is concrete.** `kith-auth may` answers "may this person use this agent", nothing about tools. Tools: for
  an invitee, connector grants are `agent@<her>` rows on profiles she owns or was lent (`granted()` in kith-auth); for
  agents, `--agents` means `helpers=` on her membership row. For the owner there is no ceiling, and `--agents` does not
  block the agent from asking another (Kai's rule that no agent is blocked from asking).
- **Invitees creating agents is new ground.** `guest_domains`, `settings.json` rules and `mcp.json` in a package count
  as the owner's consent (`agent_domains`, rules.rs). So an invitee's temp agent gets a **fixed package that kith writes**
  and an owner card before it is created. No member method can create an agent today (open decision 4).
- **Reopened after the creator's grants shrank.** Reopen re-evaluates: access the creator no longer has is removed and
  printed; a task that needs it asks again through the Access card. A revoked creator: reopen refuses.
- Its asks use the existing cards and the Needs you ring and sheet (PR #1537). In a team, team-agents T3 holds: each item runs as an ordinary ask with the member's own permissions. Team v1 is owner-only rooms, so an invitee's temp agent is in no team.

## 7. Cost limits

The existing limit does not fit as it is, so the design says what changes (`cost/views.rs`, `launch/plan.rs`):
- Today's limit is **monthly**, keyed by agent name, kept in `~/.kith/settings.json` `agents.<name>`, applies to owner
  runs, and is checked **only when a run starts**; the default `at_limit=ask` lets one-shots run. So temp agents always use
  `at_limit=hold`, and the temp budget is a **lifetime total counted from `created_at`**, not a month.
- "Anything it starts" cannot come from the ledger: a helper's cost is booked to the helper, `via` is only `ask` or
  `schedule`. The asks tree has `caller_agent`, `chain`, `cost` but is forgotten after 31 days. So the record keeps a
  **running total** (`spent_micro_usd`) updated from each run's ledger row and each ask's cost.
- Stop is "the next start is held" plus a Limit card (raise, finish, archive), not a mid-run kill. A note at 80 percent.
- For an invitee, her monthly `budget=` on her row also applies; the lower one stops it (open decision 6).
- Delete keeps the ledger rows (section 5).

## 8. Work, projects and the app

- A temp agent is a **section under the project it works in**, not a project of its own: "ios-app-rebuild" works in the
  kith project (a `projects.json` row with remotes and paths). It uses the dynamic pages template plan: a **"Temp agent"
  template** (glance: goal, state, spend of budget; sections: asks, PRs, notes), filled with `kith page fill`. Until
  that lands, the goal is a line in the plain topic list. A temp agent with no project gets its own.
- No host path draws an invited person's Work yet (`dynamic-ui.md` section 2): her temp agents show in the app only
  after that exists; until then the CLI and the agent list are the surface.
- Asks appear in the Needs you ring and sheet. Archived: the section closes, read only. Deleted: removed from Work.
- Crew shows temp agents with a small "temp" tag and the goal as subtitle; archived behind "Archived". The Keep / Delete
  card is a normal decision card. The app is a client of the CLI verbs and adds no state.

## 9. Phases

0. **Model check first.** A small TLA+ model (the `revoke-access` and `thread-writers` models as templates) of delete or
   archive against a launch, rename, revoke and undo, and the timeout default. The design is not "proposed" before it
   passes.
1. **T1 core and CLI:** record in the authority, `kith temp` verbs, launch refuses archived/deleting, access ceiling,
   running budget total, tests (state machine, double delete, same name, reopen after shrink). No UI.
2. **T2 host and walkers:** host methods, `kith ls` / memory / backup / schedules rules, revoke and invitee-access cases.
3. **T3 Work and app:** the template section, Archived, the Keep / Delete card, the tag.
4. **T4 creators:** Kai's main agent creates temp agents when it splits work; learnings to permanent agents.
5. **T5 temp agents in teams (if approved):** a temp agent as a member or lead of a team-agents goal. The lead seat, items,
   delivery and sweep are team agents' P0-P2, not repeated here; T5 adds only the lifespan and budget of the agent in that
   seat, and the check that the lead's `kith team` verbs refuse an archived or deleting agent. Needs team agents P0.

T1 can start after Kai's approval and the model check; T3 needs the dynamic pages template phase.

## 10. Open decisions

- open: who creates temp agents. Recommended: **both** Kai (by asking, or `kith temp new`) and his main agent when it
  splits work (T4).
- open: can a temp agent be a lead or member of a team (`docs/plans/team-agents.md`: a lead is today an existing agent set on
  a room, product-lead or pm; items are `kith ask --bg` to member agents)? Team agents already covers the lead, goals, items,
  delivery and stuck handling; a temp agent would add only the lifespan. Recommended: **yes**, as T5, after team agents P0.
- open: the default at the end when Kai never answers. Recommended: **archive** after 7 days (reminder at 3); delete is
  never a default.
- open: may **invited people** create temp agents at all? Recommended: **not in T1**; owner only first, then invitees
  with the fixed package and an owner card. Person removal (not revoke): their temp agents are archived, the owner
  decides after.
- open: does a temp agent get its own GitHub repo? Recommended: **no** (one repo per experiment is settled against);
  `kith temp keep` makes it permanent with a repo.
- open: default budget. Recommended: a setting, 20 USD, shown at `new`; for an invitee the lower of that and her
  `budget=`.
- open: after delete, is the name freed by clearing everything, or reserved by the tombstone? Recommended: **freed once
  cleared**, tombstone kept for the id.
- open (designer): learnings are not saved when the Keep / Delete card times out on its default. Recommended: the timeout
  archives and offers the learnings again on reopen; they are filed only on a yes.
- open (designer): creation is owner-only. Same as the invitee line above; the designer drew the owner path only.
- open: verb names. Recommended `kith temp new|finish|archive|reopen|keep|delete|ls` (`wake` is taken).

## 11. Edge cases checked

Reopened after grants shrank (6); deleted with a run or PR open (2, 5); done and no answer (2); agent list, Work, cost
ledger, memory search, backups, schedules (3, 5, 7, 8); same name, delete twice, reopen while working (2); old data:
every existing agent is permanent, nothing migrates (flow manager notes could become temp agents later, note only).

Found while designing, not part of this plan: `kith new` checks only that the folder is absent, so a name whose agent
was removed by hand inherits its old rows and hidden host chat. Logged for coder.

## 12. What the architect changed

Record moved from a core table into the authority (with a tombstone and `creating` / `deleting` states); revoke reworked
(per-run creator check, no archive on revoke); the grant ceiling made concrete; the budget redone (lifetime total,
running spend, `at_limit=hold`); backup changed to no repo per temp agent; delete widened to everything keyed by name;
launch refuses archived agents; `wake` renamed `reopen` and `keep` added; Work section under a project; model check
added before T1; Kai's questions added as open lines.

