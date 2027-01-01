# Plan: dynamic project pages from templates

Status: **approved** 2026-12-02 by Kai ("approve"), **partly built** (checked against the code 2027-01-02). Built: P1, the
blocks contract and its renderers, and P2, kinds and the owner's project page (#1568, #1569, #1577, #1580, #1581). Not built:
P3 (a kind's `refresh` and `freshFor` are read and the page says "as of", but nothing refreshes a page by itself, and there is
no ProjectPage.tla), P4 (`projectPage` is still owner-only) and P5 (no proposals; `kith page bind` applies directly).
Section 2 and the unticked boxes in section 6 are as written on 2026-12-02.
Drawn design: https://claude.ai/artifact/8ygyc1gfyMerqkMAcTktRU (source `~/Workspace/design/kith/dynamic-ui/gen2.py`).
Inputs: the designer's templates and blocks (2026-12-02), the architect's templates placement (2026-12-02, code read at
origin/main 7c2d16b47). This version replaces the first draft of #1520 (blocks agents compose per message, a personal
shaped Work page); that draft's pieces that still apply are kept, the rest moved to Later or dropped (section 7).

## Kai's words

2026-12-02: "lets discuss a bold thing, how can we make the ui dynamic for users on ios app?" Asked which of three
options he meant, (a) agents post rich interactive content, (b) UI changes ship without TestFlight, (c) each person
shapes their own app, he said: "I was thinging, a and b and c, so for example, people can shape their own work page
with their own content".

Then, the same day, changing direction: "I am thinking of, blocks aren't compiled while sent, but predefined from
ofrequent works, and build a flow and script for that kind of work. Also, dynamic here is not about sending, but more
about dynamic work page for each project. 7. kith draw it". He then asked to see the design.

## 1. Decisions and rules

**The idea.** Each project's page on Work is shaped by a **template** (a "kind") made for a frequent kind of work:
release, job application, trip, bug hunt. A template is fixed ahead of time. A **flow** (the work's steps, as agent
instructions) and a **script** (a deterministic step that needs no model) fill it through kith (`kith page fill`).
**Blocks** are the parts the templates are built from. Kith draws the page; the flow never sends layout or styling.

**Decided (2026-12-02):**
- Chrome stays native and fixed: navigation, the main chat, the Work / Feed / Crew frame. Content inside a project page
  is blocks drawn by native components from the designer's design system.
- Blocks are data, never code. A template is files of data plus scripts that run inside agent runs; the host and the app
  never run a kind's code. This is what keeps it inside App Store guideline 2.5.2.
- Blocks join a new contract (`serve/contract/blocks/`), so iOS, desktop and web draw the same blocks. The CLI and
  core stay the authority.
- The designer owns the block set and the styling. A template chooses blocks and slots; an agent fills values.
- Build order: P1 to P5 below. Chat and Feed blocks, and the personal Work page, are later (section 7).

**Rules for every phase:**
- No mock content outside `#if DEBUG`. Fixtures and gallery screens are debug-only.
- No agent steps, step rows or folds of agent work anywhere in the app. Sections show outcomes: counts, states, dates,
  things made. `progress` counts outcomes only.
- Grants are never exceeded. A viewer sees what the method behind a section answers her now.
- Nothing changes on a page without the owner's tap on a Kith-drawn card. Runs propose; fills only write data into a
  shape that was already accepted.
- Local runs minimal: CI is the test. Workers format, run one clippy, and run the tests they changed.
- A UI package checks the designer's prototype first (`agents/designer/files/kith/proto/index.html`) and the drawn
  artifact above, and asks kith:designer when unsure.

**Settled 2026-12-02 (Kai), in his words:**
- settles 2026-12-02: asks keep the agent tint. Kai: "tinted". The host applies the author agent's colour; nothing a
  template or agent supplies chooses a colour. (A `choice` or `form` is the tinted decision card of DESIGN.md Reply
  cards.)
- settles 2026-12-02: shared pages refresh only when opened. Kai: "only when open". Originally about an invited
  person's panels; now: a shared page refreshes when she opens it, as the owner's run, at most once per `fresh_for`
  (the exact rule is an open decision below). The owner's own sections may refresh on a schedule.
- settles 2026-12-02: state lives in core.db. Kai: "yes". Bindings, section data and proposals are core.db tables;
  the core shares the transaction with a revoke and `kith page` stays CLI-first.
- settles 2026-12-02: DESIGN.md's rule "the host builds every card; agents send nothing new" is reversed for blocks.
  Kai: "YES". Host-only cards (Approval, Access, Key, Command, Draft) stay host-built, and a block may never copy
  them. The designer edits DESIGN.md in phase P1.
- settles 2026-12-02: one layout per Mac now, open to one shared later. Kai: "one layout per max, but will move to one
  shared in future". See 5.1 for what keeps it open.
- settles 2026-12-02: the preview is a Kith-drawn host card. Kai: "kith draw it". Every change (a new kind, a binding,
  a section) shows a card Kith draws from the template's samples, with real host sections. An agent cannot make or copy
  the card.
- settles 2026-12-02: scripts fill templates through kith, not through free-form agent output. The earlier open
  question, whether agents may send blocks as fenced text, falls away: `kith page fill` is the one write path.

## 2. What exists today

- **A project is a row in `projects.json`** (`{remotes, paths, parent?, home?}`), written by `kith kernel project-id`
  (`core/kernel/src/project/mod.rs`). Python stays the source of truth until that verb is switched. Per-project notes
  live in `~/.kith/projects/<ID>/`. **No project row exists in core.db.**
- **Which projects an invited person shares lives in the host**, as `people.projects` in serve.db
  (`serve/host/src/store/people.rs`). `guard` (`serve/host/src/api/roles.rs`) reads it for `send` and
  `setThreadProjects`. **The Work page is owner-only today:** `workItems` and `topicEntries` have `who: ["owner"]`
  (`serve/contract/host/contract.json`). No host path draws an invited person's Work yet.
- **Job definitions are files, run state is in the core.** Definitions are `<agent>/jobs.json`; the core keeps run state
  in core.db (`core/runtime/src/schedules/mod.rs`; `edit.rs` writes jobs). The schedule fire already gives once per
  slot, never stacks, never for a revoked person, run now. A job with `person` runs as that person
  (`kernel/bin/kith-sched`).
- **Child tools post as the run that started them.** `kith feed post` sends `feedPost` on the owner run's socket; the
  host takes the author from the token (`core/kernel/src/permit/feed.rs`, `serve/host/src/runauth.rs`). Owner codex
  runs cannot reach `owner.sock` (rule, 2026-12-01). The run socket refuses a line over 64 KiB and an argument over
  4096 characters.
- **Invited people are denied by default.** `guard` lets through only `MEMBER_METHODS`, generated from each method's
  `who` in the contract, and `shape` trims every answer (`roles.rs`). `memberFeed` (`serve/host/src/feed/member.rs`)
  shows a person only the posts of rooms she has a seat in.
- **Agent packages** are pinned, read-only snapshots in `~/.kith/store/<agent>@<hash>`. The "self-edit" design (settled
  2026-12-01: an agent changes its own package through `kith self apply`, instructions at once, code via a diff card)
  is a design only; `kith self apply` is not in the code at origin/main. Kinds stored in packages depend on it (P5).
- **Rich cards** (`serve/host/src/rich_card.rs`; `apps/ios/Kit/Sources/KithKit/Models/RichCard.swift`;
  `apps/desktop/src/shared/rich-card.ts`) are a small version of blocks and stay until blocks replace them.
- **Old data and old builds.** A project with no binding looks as it does today. Builds from before this ignore the
  new methods and keep today's native project page. Existing messages render unchanged.

## 3. Design: templates and project pages (the designer)

### 3.1 What a template is

A fixed page for one kind of work that happens often, defined once and reused for every project of that kind.

| Part | What it holds |
|---|---|
| `kind` | "Release", "Job application", "Trip". Shown under the project name in the bar and on Work |
| `owner` | The agent whose flow fills it (coder, careers, personal) |
| `sections[]` | In order, each has `title`, one `block` type, `fills` (the fields the flow writes), `refresh` (on an event, on a schedule, or when opened) and `who` (`owner`, or `members` for a shared project) |
| `asks[]` | The decisions the flow raises. They show as tinted asks in Waiting on you, never inside a section |
| `glance` | One section that Work shows for the project (a progress bar or 1-2 metrics) |

**The flow and the script.** The agent's routine or skill does the work and writes values into the page's slots through
kith (`kith page fill`). Kith draws the page. A value that fails the block's checks keeps the last good value, and the
section shows "Couldn't refresh · <time>".

**The page frame, the same on every project page:**
1. Compact bar: back, the project name with the `kind` line and member faces, then the menu.
2. Waiting on you: the template's asks, tinted in the asking agent's colours (Kith adds the tint).
3. The template's sections.
4. Topics: the host's topic rows. Every project keeps these.
5. Files (`host:files`), when the project has any: the newest six, with all of them behind the header. Part of the
   frame like Topics, not a template section; a plain page shows it under its topic list.
6. A footer line: "<kind> template · <owner> fills it <when>".

The project dock reads "Ask about <project>…". A project with no template keeps the plain topic list (v52 `p:`).

**What the person can change.** Long-press a section title: Move, Rename, Hide. Ask in the project dock to add a
section (3.4). The layout is kept per Mac. The template itself changes only through a Kith card.

### 3.2 Three templates

| Template (owner; example page) | Waiting on you | Sections: block, fills, refresh |
|---|---|---|
| **Release** (coder; Kith) | "Ship 0.1.5 to TestFlight tonight?" Ship tonight / Tomorrow 9:00 | Next release: `progress` PRs merged + `metric` (main, build, testers), on each merge. What's in it: `rows` (user-visible changes with PR numbers), on each merge. Checks: `facts` (CI, TestFlight, cloud, Macs), on each CI or deploy event. Released: `rows` (version, PR count, date), on release. Glance: the progress bar |
| **Job application** (careers; Job search) | "Apply to Canva today? It closes Fri." Apply today / Skip this one. Sending still goes through the host Draft card | Pipeline: `metric` (applied, replies, interviews), each morning and on each reply. Next: `rows` (interviews, closing dates), on calendar or email events. Applications: `rows` (company, role, stage word), on a new link or reply. Glance: applied and interviews |
| **Trip** (personal; Taipei · EAP expo, shared with Jasmine) | "Hotel for 12-16 Dec?" Da'an · $182 / Xinyi · $214 | Countdown: `metric` (days to go, budget `who: owner`, booked), each morning. Plan: `rows` by day, on a booking. Bookings: `facts` (flights per person, hotel, booth, insurance), on a booking. Glance: days to go and booked |

### 3.3 Jasmine's view of a shared project

- Same template, same page. Kith shows only sections whose `who` includes her. Owner-only fields drop out (the trip
  budget). Values about Kai become hers ("Flights: yours · CI 52 / CI 51").
- Asks waiting on Kai show to her as state only ("Hotel: Kai is choosing"). Asks addressed to her are tinted and
  answerable.
- Topics: only the ones she is in.
- The owner's flow fills the page on the owner's runs. Opening the page starts a refresh as Kai's run, not hers (see
  the open decision on who pays).
- She can't ask the owner agent anything unless it is shared with her.
- Her section order is hers, kept on Kai's Mac (one layout per Mac).

### 3.4 A new kind of work becomes a template, and adding a section

**A new template.**
1. The agent notices. After doing the same kind of work a third time (careers, after the third application done the same
   way), it offers a template.
2. Kith draws the offer card in that chat, tinted in the agent's colours: the title "Make "Job application" a
   template", where it comes from ("From the 3 you did the same way"), the section list with each block type and what
   fills it, when the agent fills it, a sample built from the real work, **Make template** (ink) and **Not now**, and
   "Drawn by Kith. Reply to change it."
3. After the tap, the card folds to "Made Job application a template · 9:21 · Undo", the past work moves onto a new
   project page (Job search), and the agent adds an `open Job search` link.
4. **Not now** folds the card. The agent doesn't offer the same template again for 30 days unless asked.

**Adding or changing a section.**
1. The person asks in the project dock: "add TestFlight crashes to this page".
2. The agent that owns the data answers in one line. Kith draws the card: "Add to Kith", the section drawn as it will
   look with live values, "Goes under Checks", **Add to page** and **Not now**.
3. After Add, the card folds to "Added Crashes to Kith · Undo" and the section appears where the card said, marked New
   until the person leaves the page.
4. Rename, move and remove work the same way, or by long-press. Nothing changes until the person taps.

### 3.5 Prototype and board

The drawn design is the artifact linked at the top (source `gen2.py`, which reuses the blocks in `gen.py`). The
`blocks` reference board (each block in each place, light and dark, Dynamic Type at default and AX3, with its
fallback) is also the spec board for coder. Both are rendered through the taste-check before they are shown.

## 4. Design: the blocks as parts (the designer)

Look and words come from Kith Imported v52 and Kith Playable; type, colour and page rules from
`docs/design/DESIGN.md`. Where they disagree on content, v52 wins. Blocks are flat, one level: a section holds blocks,
blocks never hold blocks.

### 4.1 The 10 blocks

**Shared fields:** `type`; `id`; `fallback` (plain text, required; the host writes it from the fields if missing);
`alt` (required on `image` and `chart`). **Added by the host, never by an agent:** `agent`, `topic`, `updated`,
`answered`. **Tones:** `neutral`, `good`, `bad`, `waiting`; `good` and `bad` always come with a word or sign.

| Block | Purpose | Fields | Limits | Accessibility |
|---|---|---|---|---|
| **text** | Words | `md` | `body` or `note`; no headings; folds past 600 chars | Grows with Dynamic Type |
| **rows** | A short list | `items[]` {`lead`, `title`, `sub`?, `trail`?, `tone`?, `open`?} | 1-12 items; `lead` is a face, logo, thumbnail, icon from a closed list of about 24, or none | One element per row; `trail` moves under the title at AX sizes |
| **facts** | Label and value pairs | `items[]` {`label`, `value`, `tone`?} | 1-8 items | Label above value at AX sizes |
| **metric** | One to three numbers | `items[]` {`label`, `value`, `unit`?, `delta`?, `tone`?, `spark`?} | 1-3 items; `spark` at most 30 points | Items stack at AX sizes; the sparkline is hidden from VoiceOver |
| **chart** | A trend or comparison | `kind`, `series[]`, `unit`, `alt` | `bars` up to 7; `line` up to 60 points, 1-2 series; no pie, stacked, area or dual axis | `AXChartDescriptor`; becomes `facts` at AX sizes |
| **image** | One picture or poster | `file` (a host file ref, never a URL), `alt`, `caption`?, `ratio`, `video`? | `wide`, `square` or `tall` | `alt` required |
| **choice** | A question only the person can answer | `ask`?, `options[]`, `multi`?, `until`? | 2-4 options; one per container, last. Shown in Waiting on you, never inside a section | Each option a button; folds to "You picked ..." |
| **form** | A few things at once | `fields[]`, `submit` | 1-6 fields; never password, key or secret | Stock controls |
| **progress** | How far an outcome has got | `done`, `total`, `label` | One bar; outcomes only, never tool steps | Read as "12 of 14 merged" |
| **link** | Points elsewhere in Kith or on the web | `to`, `id` or `href`, `label`? | The host resolves each target for the viewer and drops what she can't reach; `https` only | A link, not a button |

Changed from the first proposal of 12: `row` and `list` merged into `rows`; `facts` added (the Info card);
`divider` cut; "link to a topic room" widened to `link`; `progress` narrowed to outcomes only. The Plan card is
dropped, since a step list breaks the no-steps rule. Old cards map on: Info to `facts`, News to `rows`, Numbers to
`metric` + `chart`, Options and Decision to `choice`, Form to `form`.

**Asks keep the agent tint** (settled). **Host-only cards** (Approval, Access, Key, Command, Draft) are never blocks:
they carry authority (a grant, a secret, a command on the Mac, sending as you). No block may say Allow / Deny, show a
lock or shield, or ask for a key; the host rejects `choice` options that copy those words.

**The plain-text fallback.** An app that doesn't know a block's `type`, or a block that fails the host's checks, draws
its `fallback` as `text` with no warning. An unknown interactive block still shows numbered options and a typed reply
answers it. Telegram, Slack, notifications and the lock screen always get the text twin.

**What a block may not control:** look (font, size, weight, colour, padding, alignment, size, position, order, radius,
animation); content outside its fields (icons off the list, emoji as icons, raw HTML, scripts, expressions,
conditions, remote URLs, deep links outside `link`); things the host owns (the author, "Your turn" and its rank, Feed
order, notification loudness, badges and counts).

### 4.2 Where blocks go now

| Place | Holds | Notes |
|---|---|---|
| **Glance** (shown on the Work list for a project) | up to 4 blocks, read-only | `metric` or `progress`; no `choice` or `form` |
| **Page section** (in a project page) | up to 20 blocks across the page | Page style; `rows` use the 46 pt Work row; 6 shown then "See all"; no `choice` or `form` (asks live in Waiting on you) |

States: loading is a skeleton shaped like the block; a section resent with the same data crossfades in 120 ms; empty
shows the section's `empty` sentence or is left out; a block that fails checks shows its fallback; a section that
can't refresh keeps its last good blocks and adds "Couldn't refresh · 2h ago" (tap retries); stale is "as of 9:40"
past `fresh_for` (1h, 1d, 1w), nothing dimmed. Dark mode uses roles only; agents never pass colours. Chat, room and
Feed places are Later.

## 5. Architecture (the architect)

```mermaid
flowchart LR
  subgraph Mac["Kai's Mac"]
    kinds["kinds: kernel/kinds, agent role/kinds (files)"]
    run["owner run or job: flow + fill script"]
    core["core, core.db: project_pages, section_data, page_proposals, validator"]
    host["host: host sections, projectPage, cards"]
  end
  subgraph Apps["iOS, desktop, web"]
    r["native block renderers in a fixed frame"]
  end
  kinds -- "read" --> core
  run -- "kith page fill (pageFill on run socket, or owner.sock)" --> core
  host -- "page.get as the viewer" --> core
  host -- "sections, resolved as the viewer, through the relay" --> r
  r -- "pageAccept, pageEdit, pageUndo" --> host
```

### 5.1 Kinds ("work kinds") as files

A kind is a folder of files, shipped like a skill. It is not a core.db row.

```
kinds/<kind>/
  kind.json     sections, their block schema, who fills each, refresh, audience, the inputs asked at bind
  flow.md       the work's steps, as agent instructions (skill-shaped)
  fill/<id>     optional deterministic scripts that print a section's blocks as JSON
  sample.json   sample fills, so a preview can be drawn before any real run
```

- **Where they live.** Kinds that come with Kith (`release`, `bug-hunt`, and the default `topics`, today's project
  page: Your turn, Last 3 days, Earlier) ship in the CLI: `kernel/kinds/<kind>/` (new). A kind one agent owns lives in
  its package: `agents/<agent>/role/kinds/<kind>/` (new). A kind is named `<owner>/<kind>`, such as `kith/release` or
  `careers/job-application`, and is versioned and synced with what owns it, like `jobs.json`. A per-project tweak is
  not a fork: it is stored in the binding as `extra` or `hidden` sections.
- **Version.** A kind's content hash. Each section carries `schema`, a hash of its block rules, and its data is stored
  with that hash.
- **Updates ship with no TestFlight**, as a CLI release or a package snapshot. The core re-reads the kind and the host
  serves the new shape at the next read. A section whose `schema` is unchanged keeps its data. A changed schema blanks
  the section (its "as of" empty) until a refill. A removed section keeps its data, hidden, 30 days. TestFlight is
  needed only for a new block type or section kind.
- **Each section in `kind.json`:** `id`, `title`, `place` (`page`, or `glance`); `blocks` (allowed types and limits,
  checked by the core); `fill` (`host:<source>`, `agent:<agent>`, or `script:<id>` run by `agent:<agent>`); `refresh`
  (`on_open`, `cron:<expr>` or `on_change`, plus `fresh_for`); `audience` (`owner` or `shared`: people the project is
  shared with who also hold the filling agent).
- **Bindings live in core.db**, beside the layouts (settled):

```
project_pages(project TEXT PRIMARY KEY, kind TEXT, kind_hash TEXT, inputs JSON, extra JSON, hidden JSON,
              rev INT, prev JSON, at INT)
section_data(project TEXT, section TEXT, schema TEXT, blocks JSON, filled_by TEXT, run TEXT, rev INT, at INT,
             PRIMARY KEY (project, section))
page_proposals(id TEXT, project TEXT, agent TEXT, chat TEXT, entry TEXT, based_on INT, op JSON, state TEXT, at INT)
```

`project` is the projects.json id; the core checks the id exists and does not copy the registry. No row means the kind
`kith/topics`. `inputs` holds what the kind asks at bind time (trip dates, a job posting URL). **Keeping one shared
layout across Macs open:** state is keyed by project id and person id, never by Mac; sections name ids only, with no
Mac-local paths; `rev` and `prev` can serve as the base of a later merge; a section whose source isn't on this Mac
draws nothing. The sync itself is not designed here.

### 5.2 The flow and the script, in today's terms

| Part | Today's thing |
|---|---|
| The flow | `flow.md`, a skill the section's agent reads when it works on that project |
| The script (no model) | `fill/<id>`, run by the agent's run or a job, never by the host |
| When it runs | jobs in the agent's `jobs.json` made at bind time, `page-<project>-<section>` (`cron`), or "run now" from the host on `on_open` / `on_change` |
| How it writes | `kith page fill <project> <section> --json -` (blocks on stdin) |

- **How `kith page fill` writes**, the way `kith feed post` does: inside an agent run (or a tool it started) as
  `pageFill` on the host run socket with the run's token, which the host forwards to the core with the identity it read
  from the token; from Kai's own shell or launchd over `owner.sock`. That also covers owner codex runs. In one
  transaction the core checks the project is bound, the section exists in the current kind (or `extra`) with the same
  `schema` the writer read, the section's `fill` names the writer's agent, and the blocks pass the validator under the
  section's rules. Only then does it write `section_data` and bump `rev`. A fill that started before a kind update or a
  section removal is refused, so it can't land on the wrong shape.
- **Who runs a fill:** always the owner's run of the section's agent, as an owner job with no `person`. Guest and
  room-person runs can't fill. A section's data is the owner's words; who sees it is decided by `audience`, which the
  owner accepted.
- **Refresh.** `cron` sections fire through the core's schedule fire (once per slot, no stacking, never paused).
  `on_open` and `on_change` use "run now" on the same job, only when the data is older than `fresh_for`; a busy job is
  never queued twice, and the section shows "as of <time>" until the fill lands.
- **Host sections** (`host:topics`, `host:asks`, `host:prs`, `host:files`) need no run. The host builds them at read
  time, as the viewer.

### 5.3 New kinds and changes, and previews as cards

Every change goes through a Kith-drawn host card and a rev check in the core:
1. **A new kind.** An agent writes the kind folder in a scratch copy and runs `kith kind propose <path>`. The core
   checks `kind.json` against the blocks contract, `sample.json` against the section rules, that `fill` agents exist,
   and that `shared` sections name only agents the owner may grant. The host posts the **Kind card** in the agent's
   chat (the page drawn from `sample.json`, the sections, who fills each and how often, what invited people would see,
   the jobs it would add). Accept writes the folder into the agent's package through `kith self apply` (the diff of
   `fill/` scripts shown, since they are code), or into `kernel/kinds/` by a coder PR for kinds that ship with Kith.
2. **Binding a project.** `kith page bind <project> <kind> --inputs -` stores a proposal. The **Project page card**
   shows the page drawn from samples with real host sections, and the jobs it will add. Add binds the project and
   writes the jobs in one core transaction plus the `jobs.json` writes under the schedule lock. Undo restores `prev`
   and removes the jobs.
3. **Changing sections.** `kith page propose <project> --op add|remove|move|rename|audience` makes the same kind of
   card, showing the page after the change. Add calls `pageAccept {proposal, rev}`, applied only if the proposal is
   open and `based_on` equals the live `rev`. Kai's hand edits are `pageEdit {project, rev, op}`. Making a section
   `shared` is a widening, so it is a card every time and never applies at once.
4. **Who may accept:** the owner only. An invited person can't change a shared project page.

### 5.4 Access

A new member method `projectPage {project}` answers an invited person only when the project is in `people.projects`
for her, she is not held (`core_revokes`), and at least one section is hers. A section is hers when it is `shared` and
its filling agent is one she `may_use` now (for a `host:` section, at least one agent of the project she holds). Host
sections are built as her: the topics she is in (`memberFeed`'s basis), never Kai's other topics. Every `link` is
resolved for her and an unreachable target is dropped. `owner` sections, inputs, jobs, `filled_by` run ids and the
kind's own name never reach her. The answer goes through `shape`. No other new method is a member method (`pageAccept`,
`pageEdit`, the kind and bind cards are owner-only).

**Revoke.** Project pages are the owner's, so a revoke deletes nothing. Her reach ends because `projectPage` checks
held and `may_use` on every call and fails closed. Undoing the revoke restores her view with no write. Unsharing a
project ends her view at the next call. **Old builds** never call `projectPage`. **Stale pages:** a section older than
`fresh_for` shows "as of <time>"; opening a shared page triggers a refresh as the owner's run.

**Rules that must stay true:**
- **A1, never wider.** What she sees of a section is either built as her (host sections), or owner-filled blocks of a
  section the owner marked `shared`, filled by an agent she holds now.
- **A2, the shape is fixed when written.** A fill lands only in the section and schema it was written for, by the
  agent the kind names.
- **A3, data, not code.** The host and the app never run a kind's code. Blocks stay the 10 types with fallbacks.
- **A4, nothing changes without a tap.** Kinds, bindings, section changes and widening the audience change only
  through the owner's tap on a host card.
- **A5, revoke ends reach on the next call.** The undo restores it exactly, with no write.
- **A6, unknown things degrade.** An unknown type, version, field, or a block failing a check becomes its `fallback`;
  an unknown enum reads as its `unknown`.

| Property | Rows needed |
|---|---|
| invitee-access (`guard`, `member_may`, `MEMBER_METHODS`, `shape`, `event_for` in `roles.rs`) | `projectPage` in `MEMBER_METHODS` with its reason. Her answer contains only sections that are (`shared` and filler granted now and project shared); host sections equal the member-call answers built as her; links are dropped per viewer; refused while held and for a project not shared with her |
| revoke-access (TLA+; `person_suspend`, undo, remove in `core/runtime/src/authority/revoke.rs`; models in `verification/revoke/`) | `projectPage` after a suspend returns nothing and the undo restores the same view. Unsharing ends it at the next call. If the share list moves to the core, suspend keeps it so the undo restores it, and remove deletes it |
| run-tokens (`core/runtime/src/runs.rs`, `core/api/src/table/runs.rs`) | Core `run.pageFill` and `run.pagePropose` are refused for every guest and room-person token. Host `pageFill`: an owner token only, and the token's agent must be the section's `fill` agent |
| schedule-fire (`core/runtime/src/schedules/`) | Bind and Undo add and remove `page-*` jobs. "Run now" on open keeps its rule: a busy job says busy and doesn't take the slot |
| agent rename (`core/kernel/src/rename`) | Kinds move with the package folder. `section_data.filled_by`, `fill` agents in `extra` and `page-*` job ids join the re-key list |
| new: `verification/project-page/ProjectPage.tla` (replaces the first draft's WorkPage.tla; new directory) | Actions: propose, revise, accept (rev CAS), undo, hand edit, kind update (schema change), a fill started before the change and landing after it, run now against a cron fire, share/unshare, suspend, undo of the suspend, rename. Must hold: no fill under a stale schema or into a removed section; nothing over a newer rev; she never sees an `owner` section or a section whose agent she lost; the undo of a suspend restores her view exactly. It passes before P3 is `proposed` |

### 5.5 Contract, versioning and the renderers

**A fourth contract, `serve/contract/blocks/contract.json`** (new), beside the cloud, host and kernel contracts
(`serve/contract/README.md` gets a row). It defines the 10 blocks and their fields, the closed lists (`lead` kinds,
about 24 icon names, `link` targets, form field kinds, tones, chart kinds, image ratios), the places (`glance`,
`page`; chat, room and Feed come later) with limits, and the section kinds. The host contract uses these types by name.
`serve/contract/gen.mjs` gets one new form, a tagged union `{ "union": "type", "variants": {...}, "unknown":
"fallback" }`, and writes `apps/ios/Kit/Sources/KithKit/Models/Blocks.gen.swift`,
`apps/desktop/src/shared/blocks-contract.gen.ts` and `core/kernel/src/blocks/gen.rs` (the host depends on
`kith-kernel`, `serve/host/Cargo.toml`). Each carries `CONTRACT_SHA256` and CI runs `gen.mjs --check`.

**Ships by a CLI or host release, no TestFlight:** kind updates, new default kinds, new section sources (host code),
fill scripts and flows, wording and order. **Still needs TestFlight:** a new block type or renderer-drawn field, a new
`lead` kind, icon, `link` target or form field kind, a new section kind, the frame and navigation, design tokens,
renderer fixes. The closed lists are what to grow carefully, since each addition costs one build.

**Renderers.** `apps/desktop/src/renderer` serves desktop and web; there are two renderers, a React one in
`apps/desktop/src/renderer/blocks/` over `blocks-contract.gen.ts` and a SwiftUI one in
`apps/ios/Kit/Sources/KithUI/Blocks/` over `Blocks.gen.swift`. They share no code. They share fixtures in
`serve/contract/blocks/fixtures/` (one per block type and place, each with its twin text), `unknown/` (a type, field
and enum value from a newer contract) and `compat/` (older shapes). Every side's tests decode all of them and the host
validator test checks the twins. A debug-only gallery screen in each app draws every fixture against the designer's
board.

### 5.6 Risks

- **Look-alike UI.** Agent content dressed as a permission card or a preview card. Host cards are never blocks, the
  validator refuses their words, and the Kind and Project page cards are host-drawn.
- **A fill landing on the wrong shape.** A2 and the schema check in the core's transaction hold it.
- **Prompt-injected proposals.** A proposal only rearranges what the owner can reach and shows as a card before it
  applies (A4).
- **Silent spend.** A shared page refresh is the owner's run; see Open decisions.
- **Two kinds of card.** Rich cards stay until blocks replace them; callers move first, old code is deleted after.

## 6. Phases

Each package starts with the designer's drawn design and `blocks` board. P3 starts only after ProjectPage.tla passes.

### P1: blocks contract, validator and renderers (one TestFlight build, with P2's project-page view)
Files: `serve/contract/blocks/` (contract, `fixtures/`, `unknown/`, `compat/`; new); `serve/contract/gen.mjs` and
`serve/contract/README.md`; generated `core/kernel/src/blocks/gen.rs`, `Blocks.gen.swift`, `blocks-contract.gen.ts`
(new); `core/kernel/src/blocks/{mod,validate,twin}.rs` (new); `apps/ios/Kit/Sources/KithUI/Blocks/`,
`apps/desktop/src/renderer/blocks/` (new); gallery screens; `docs/design/DESIGN.md` blocks section (designer).
- [ ] Every fixture decodes on all three sides.
- [ ] Unknown types, fields and enum values degrade as A6.
- [ ] The validator refuses each limit, a remote image, an icon off the list, a secret form field and host-card words,
  and writes `fallback` and the twin the same way every time.
- [ ] Every fixture draws in glance and page places, light and dark, at default size and AX3, matching the `blocks`
  board.
- [ ] No fixture content is reachable outside `#if DEBUG`.

### P2: kinds and the owner's project page
Files: `core/kernel/src/kinds/{mod,load,check}.rs` and the `kith kind list|show|check` verbs (new); core.db migrations
for `project_pages` and `section_data`; rows `page.get` and `page.fill` (`core/api/src/table/pages.rs`, new);
`kith page show|fill` and `kith page bind` (owner-only, applied directly in this phase); `kernel/kinds/{topics,release,
bug-hunt}/` (new); `serve/host/src/pages/{mod,host_sections}.rs` (new), `pageFill` in `serve/host/src/runauth.rs`, and
an owner method `projectPage` in `serve/contract/host/contract.json`; the apps' project page drawn from sections,
opened from Work.
- [ ] `kith page bind kith kith/release` and a fill script make the phone show the release page.
- [ ] Editing `kernel/kinds/release/kind.json` in a CLI release changes the phone's page with no app update.
- [ ] A fill whose schema or section changed is refused.
- [ ] An unbound project looks as it does today (`kith/topics`); old builds keep today's page.

### P3: flows and refresh (ProjectPage.tla passes first)
Files: jobs made and removed at bind time (`core/runtime/src/schedules/edit.rs` path); "run now" on open and on change
in the host; `fresh_for` and the "as of" line; the `flow.md` convention in the kinds; a careers `job-application`
kind and a personal `trip` kind (in their packages, by builder); `verification/project-page/ProjectPage.tla`.
- [ ] Opening a stale page starts exactly one run, a busy job is not queued twice, and the section shows "as of" until
  the fill lands.
- [ ] A cron refresh fires once per slot.
- [ ] Unbinding removes the jobs.
- [ ] A failed fill keeps the last good value and shows "Couldn't refresh · <time>".

### P4: shared project pages for invited people
Files: the share list moved into the core authority (if agreed, see Open decisions); `projectPage` added to
`MEMBER_METHODS` (contract `who`) with `shape` for sections and links in `serve/host/src/api/roles.rs`; section
`audience`; the invitee-access, revoke-access and run-tokens rows; the project page on the invited person's side.
- [ ] Jasmine sees only `shared` sections whose agent she holds, and host sections built as her.
- [ ] An `owner` section never reaches her.
- [ ] Opening a shared page refreshes at most once per `fresh_for`, as Kai's run, and never while no one has it open.
- [ ] After a revoke she gets nothing, and the undo brings back the same view; unsharing ends it at the next call.

### P5: changing pages and making kinds by asking
Files: core `page_proposals` and rows `page.propose|accept|undo|edit` and `kind.propose`; host Kind card and Project
page card (previews from `sample.json`) plus `pageAccept`, `pageUndo`, `pageEdit`; the self-apply hook for kinds
stored in packages (waits on `kith self apply` landing); P2's direct `kith page bind` becomes a proposal.
- [ ] Kai asks careers for a job-application page, sees the card drawn from samples, taps Add, and the project is bound
  with its jobs; Undo removes them.
- [ ] A proposal over a newer rev is refused.
- [ ] Making a section `shared` always shows a card.
- [ ] The card is host-drawn and an agent cannot produce a lookalike.

## 7. Later

- Blocks in chat, rooms and the Feed: `post_blocks`, `blockAnswer`, the Feed `block` attachment, `MemberPost.block`,
  update in place by id (the first draft's phases 2a and 2b).
- The personal Work layout: `work_pages` per person, her own sections and long-press menus on her own Work.
- Fills by guests ("her own section in a shared project").

Dropped from the first draft: per-person panels in serve.db and `panel_put` (section data now lives in core.db, keyed
by project); free sections an agent composes by asking (sections come from a kind or a proposal against one); the
fenced-text question; `pageShare`.

## 8. Open decisions

- settles 2026-12-02: move `people.projects` from serve.db into the core authority before shared pages (P4), so revoke, undo and
  rename treat it like grants. (rec: yes. Today it is the only reach list outside the core. Kai's leaning: yes.) Kai: "approve" (took the recommendation).
- settles 2026-12-02: kind updates. (rec: apply at once. Data stays where `schema` is unchanged; a changed schema blanks the section
  until a refill; a removed section's data is kept hidden for 30 days.) Kai: "approve" (took the recommendation).
- settles 2026-12-02: a stale shared page. Opening it refreshes as Kai's run, at most once per `fresh_for`. (rec: allowed, shown in
  Kai's Usage as "refresh for Jasmine". Consistent with "only when open".) Kai: "approve" (took the recommendation).
- settles 2026-12-02: one page per project, or several. (rec: one kind per project, plus `extra` sections borrowed from another
  kind.) Kai: "approve" (took the recommendation).
- settles 2026-12-02: the designer's flag, per-section "who sees" in a template (`who` or `audience`). (rec: keep it, as the
  `audience` field, owner by default; widening is always a card.) Kai: "approve" (took the recommendation).
- settles 2026-12-02: the designer's flag, a job-application send. (rec: still goes through the host Draft card; the template's ask
  only decides to apply, never sends.) Kai: "approve" (took the recommendation).
- settles 2026-12-02: where kinds live. (rec: files in `kernel/kinds/` and agent `role/kinds/`, versioned with what owns them; the
  alternatives are core.db rows or a per-project file.) Approved with the plan (Kai: "approve"), as recommended.
- settles 2026-12-02: where a binding lives. (rec: core.db `project_pages`; a `kind` field in projects.json is simpler but can't
  carry rev, prev and proposals in one transaction.) Approved with the plan (Kai: "approve"), as recommended.
- settles 2026-12-02: fill scripts. (rec: they run only inside agent runs or jobs, never from the host or the app.) Approved with the plan (Kai: "approve"), as recommended.
- settles 2026-12-02: the model's name and place. (rec: `verification/project-page/ProjectPage.tla`; the architect's name has no
  file at main.) Approved with the plan (Kai: "approve"), as recommended.

All of the above were settled on 2026-12-02; no open decisions remain.
