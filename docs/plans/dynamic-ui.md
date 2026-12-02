# Plan: dynamic UI, blocks the agents send and people shape

Status: **proposed** (2026-12-02), awaiting Kai's approval. Design only: no code is written until Kai says yes.
Inputs: the designer's block set and shaped Work page (2026-12-02), the architect's placement (2026-12-02, code read at
origin/main 7c2d16b47). Where they differed, this plan follows the later version; the architect's file was already
aligned to the designer's 10 blocks. What still differs is in Open decisions.

## Kai's words

2026-12-02: "lets discuss a bold thing, how can we make the ui dynamic for users on ios app?" Asked which of three
options he meant, (a) agents post rich interactive content, (b) UI changes ship without TestFlight, (c) each person
shapes their own app, he said: "I was thinging, a and b and c, so for example, people can shape their own work page
with their own content". "People" includes invited people (Jasmine, say), on their side, within their grants.

## Decisions

- **Chrome stays native and fixed.** Navigation, the main chat, the Work / Feed / Crew frame. The content inside
  becomes declarative UI blocks, sent as data and drawn by native components from the designer's design system.
- **Blocks are data, never code.** No expressions, scripts, colours, sizes or remote content. Fixed native components
  drawing data is fine under App Store guideline 2.5.2; downloaded code is not.
- **Blocks join the host contract** so iOS, desktop and web draw the same blocks. The CLI and core stay the
  authority.
- **Every action maps to an existing host method with the same guard.** Guests and invited people never get more than
  they were granted. An unknown block falls back to text.
- **The designer owns the block set and the styling.** Agents choose only blocks and content.
- **Build order:** 1 blocks and renderers, 2 agents post blocks into chat, rooms and Feed, 3 pages laid out by the host,
  4 people shape their own pages. Kai's example is a person shaping their own Work page.
- **Reverses a DESIGN.md rule.** `docs/design/DESIGN.md` (Open) says "the host builds every card; agents send nothing
  new". With blocks an agent picks from a closed set and fills fields. DESIGN.md is changed in phase 1b, by the
  designer, not in this PR.

## Rules for every phase

- No mock content outside `#if DEBUG`. The gallery screens and fixtures are debug-only.
- No agent steps, step rows or folds of tool work anywhere in the app. The Plan card is dropped for this reason, and
  `progress` counts outcomes only.
- Blocks are data, never code (B3 below).
- Grants are never exceeded (B1 below). A viewer sees what the method behind a block answers her now.
- Local runs minimal: CI is the test. Workers format, run one clippy, and run the tests they changed.
- A UI package checks the designer's prototype first (`agents/designer/files/kith/proto/index.html`) and asks
  kith:designer when unsure.

## 1. What exists today

- **Rich cards are a small version of blocks.** An entry carries `data.richCard = {type, v, ref, snapshot}` and its
  `text` is the plain twin (`serve/host/src/rich_card.rs`). iOS draws known types in
  `apps/ios/Kit/Sources/KithKit/Models/RichCard.swift` (`known`), desktop in `apps/desktop/src/shared/rich-card.ts`
  (`KNOWN_CARDS`). A card that fails to decode never breaks its entry.
- **`Entry.data` is `json` in the contract** (`serve/contract/host/contract.json`).
- **Agents reach the Feed by one path.** The kith MCP tool and `kith feed post` (`core/kernel/src/permit/feed.rs`)
  send `feedPost` on the host run socket. The host takes author, chat and daily cap from the token, never from the
  request. The socket refuses a line over 64 KiB and an argument over 4096 characters (`serve/host/src/runauth.rs`,
  `serve/host/src/feed/agent.rs`).
- **Invited people are denied by default.** `guard` in `serve/host/src/api/roles.rs` lets through only
  `MEMBER_METHODS` (generated from each method's `who` in the contract), and `shape` trims every answer.
  `memberFeed` (`serve/host/src/feed/member.rs`) shows a person only the posts of rooms she has a seat in.
- **Agent HTML pages run in a web view with script on**
  (`apps/ios/Kit/Sources/KithUI/Feed/FeedPageReader.swift`). They stay for one-off documents. Blocks are the native
  way to build UI.
- **Old data.** Messages without blocks render exactly as today. Nothing is migrated.

## 2. Design (the designer)

Look and words come from Kith Imported v52 and Kith Playable (`agents/designer/files/kith/proto/index.html`); type,
colour and page rules from `docs/design/DESIGN.md` (Colors, Reply cards, Page style). Where they disagree on content,
v52 wins.

### 2.1 What changes in DESIGN.md

- **Reply cards become blocks.** An agent picks blocks from a closed set and fills in their fields; it never chooses
  how they look. The Don't "Cards an agent composes itself" becomes "Blocks an agent styles itself".
- **Old cards map onto blocks.** Info becomes `facts`. News becomes `rows`. Numbers become `metric` + `chart`. Options
  and Decision become `choice`. Form becomes `form`. Result becomes `rows`, or `link` + `facts`.
- **The Plan card is dropped.** Its step list breaks the no-steps rule.
- **Host-only cards never become blocks:** Approval (permission), Access, Key, Command and Draft. They carry
  authority: a grant, a secret, a command on the Mac, or sending as you. So an agent can never make or copy them. No
  block may say Allow / Deny, show a lock or shield, or ask for a key. The host rejects `choice` options that copy
  those cards' words.
- **Asks keep the agent tint.** Settled by Kai 2026-12-02 ("tinted"): a `choice` or `form` keeps today's tinted
  decision card (DESIGN.md Reply cards), not v52's white options. The agent never picks the colour: the host tints
  the ask with the author agent's colour role.

### 2.2 The block set: 10 blocks and the fallback rule

**Fields every block shares:** `type`; `id` (stable within a topic; sending the same `id` again updates the block in
place); `fallback` (plain text, required; if the agent leaves it out the host writes it from the fields); `alt`
(required on `image` and `chart`).

**Fields the host adds, which the agent cannot set:** `agent`, `topic`, `updated`, `answered`.

**Tones** (only where listed): `neutral` (default), `good`, `bad`, `waiting`. `good` and `bad` are green and red and
always come with a word or a sign (+, −, a check); colour is never the only signal. `waiting` is the ink dot (7 pt).

| Block | Purpose | Agent supplies | Limits | Look (iOS text style) | Accessibility |
|---|---|---|---|---|---|
| **text** | Words. The default. | `md`: paragraphs, bold, italic, code, links, one level of bullets | `body` or `note`. No headings. Up to 600 chars in chat; longer folds to the gist + "more · N lines" | body Inter 14/1.38 in a bubble; note 12.5 muted (`.footnote`) | Grows with Dynamic Type. Links are real links |
| **rows** | A short list: news, files, orders, people, PRs | `items[]` = {`lead`, `title`, `sub`?, `trail`?, `tone`?, `open`?} | 1-12 items. `lead` = agent face, person disc, service logo (by id), thumbnail (file ref), icon (closed list of about 24 symbols) or none | 1 pt line border, radius 14, rows 9/11 with hairlines. Title 13.5/600; sub 12.5 muted; meta 11 tertiary. Lead 22 pt in chat and Feed, 46 pt in Work | At AX sizes `trail` moves under the title. One element per row. A row with `open` is a button |
| **facts** | Label and value pairs (the Info card) | `items[]` = {`label`, `value`, `tone`?} | 1-8 items. A pair with no label spans both columns | White group, rows at least 38 pt; label 12.5 muted; value 13 ink, tabular figures | At AX sizes the label sits above the value. Read as "label, value" |
| **metric** | One to three numbers that matter | `items[]` = {`label`, `value`, `unit`?, `delta`?, `tone`?, `spark`?} | 1-3 items. `spark` at most 30 points, a 2 pt ink line, no axes | Value Inter 600 22 tabular (`.title2` semibold); label 12 muted; delta 12 in a tone colour with its sign | At AX sizes the items stack. Read as "label, value, delta". The sparkline is hidden from VoiceOver |
| **chart** | A trend or comparison | `kind`, `series[]` (at most 2, each {`name`, `points[]`}), `unit`, `alt` | `bars`: up to 7 horizontal bars with values. `line`: up to 60 points, 1-2 series. No pie, stacked, area or dual axis | Series 1 ink; series 2 muted, dashed. Height 120 in chat and Feed, 160 on a page. Never a dashboard | Swift Charts `AXChartDescriptor`. The host writes the `alt` summary. At AX sizes it becomes a `facts` table |
| **image** | One picture or video poster | `file` (a host file ref, never a remote URL), `alt`, `caption`?, `ratio`, `video`? | `ratio` = `wide` 16:9, `square` or `tall` 4:5. One per block | Radius 14 on a panel fill; video gets the play disc and duration; caption 12.5 muted | `alt` required and read aloud. The play disc is a labelled button |
| **choice** | A question only the person can answer | `ask`?, `options[]` = {`label`, `line`?, `picture`?}, `multi`?, `until`? | 2-4 options. At most one per container, and it comes last | Tinted decision card from DESIGN.md Reply cards: stacked options 44 high, radius 12, 13.5/500, filled with the author agent's colour role (the host applies it; the agent supplies no colour). Picked = ink border, 600. The "Your turn" ink dot stays | Each option is a button. After an answer it folds to one line ("You picked Ship tonight · 9:41"). The answer goes into the conversation as the person's own message |
| **form** | A few things to fill in at once | `fields[]` = {`label`, `kind`, `value`?, `options`?}, `submit` (a verb) | 1-6 fields. `kind` = text, number, date, toggle, pickOne. Never password, key or secret (those go only through the Key card). Chat and room only | Prefilled grouped rows, an ink `submit` button and "Not now" | Stock controls. Folds to "You sent 3 answers" |
| **progress** | How far an outcome has got | `done`, `total`, `label` | One bar. Counts things done for the person ("12 of 14 merged"). Never tool steps or percent-of-thinking | 3 pt ink bar on the line colour; label 11.5 tertiary, mono figures | Read as "12 of 14 merged" |
| **link** | Points somewhere else in Kith or on the web | `to` = topic, project, page, agent, person, file or url; `id` or `href`; `label`? | The host resolves each target and checks the viewer's grants. A target she can't reach is dropped, not greyed. `https` only | Topic or project: the `from` chip. Page, file or url: a row with a thumbnail or `doc` icon, the title, the domain and `arrow.up.right` | A link, not a button. The label names where it goes |

**What changed from the first proposal of 12, and why:**
- `row` and `list` merged into `rows`. A single row is `rows` with one item.
- `facts` added. It is the Info card, the most used report card, and its two-column layout isn't a list.
- `divider` cut. Space separates blocks; agents would scatter dividers, and the Page style has no hairlines between
  sections.
- "Link to a topic room" widened to `link`. One block reaches topics, pages, files and urls, and the host checks
  grants for all of them.
- `progress` narrowed to outcomes only, because of the no-steps rule.
- The text fallback is a rule, not a block.

**The plain-text fallback.** Every block has its `fallback` text, the twin from DESIGN.md Reply cards: `choice` gives
numbered options plus "reply 1 or 2"; `image` gives its `alt` and caption; `chart` gives its summary. An app that
doesn't know a block's `type`, or a block that fails the host's checks, draws its `fallback` as `text` (`body`) with
no warning. An unknown interactive block still shows its numbered options, and a typed reply answers it. Telegram,
Slack, notifications and the lock screen always get the twin.

**What a block may not control:**
- **Look:** font, size, weight, colour (no hex values, and no tint of its own: the host tints asks with the author agent's colour), padding, alignment, width, height, position,
  order inside a container, corner radius, animation.
- **Content outside its fields:** icons outside the closed list (emoji are never an icon), raw HTML, scripts,
  expressions or conditions, remote URLs (images come only as host files), deep links outside the `link` targets.
- **Things the host owns:** who the author is (face, name), the "Your turn" state and its rank, Feed order, how loud a
  notification is, badges and counts in the frame.

### 2.3 Composition

Flat, one level. A container (message, post, section) holds blocks; blocks never hold blocks. Items inside `rows`,
`facts`, `choice` and `form` are fields, not blocks.

| Container | Holds | How the blocks sit |
|---|---|---|
| **Chat bubble** (1:1 and main chat) | text + up to 3 blocks, at most one interactive (`choice` or `form`), last | Text in the agent bubble. Blocks sit below it in the same column at full width, without the bubble fill, 9 apart |
| **Room** (topic page) | the same as a chat bubble | Under the item header. Long text folds to the gist + "more · N lines". The PR stops strip stays host chrome |
| **Feed post** | who, when, title, 1-2 lines + one attachment block | The attachment is one of `image`, `metric`, `chart`, `rows` (3 shown), `choice` or `link`. No `form`, `facts` or `progress` in Feed: a post stays a social post |
| **Work section** | up to 4 blocks, read-only | Page style: `.headline` title on the white ground, sections 28 apart, no card fill. `rows` use the 46 pt Work row. 6 rows shown, then "See all ›". No `choice` or `form`: an answer must land in a conversation, so asks show only in Your turn and open their topic |
| **Full page** (a section's "See all", a topic overview) | up to 20 blocks | Same as a section at page width; `rows` use 2 columns at 700 pt and wider |

Desktop and web draw the same containers; only widths change.

**States:**
- **Loading:** a skeleton shaped like the block, only while the host fetches a file or a section's first data. An
  agent "working on it" is never a block state; it shows only as the topic's live line.
- **Update in place:** a block resent with the same `id` replaces the old one; changed values crossfade in 120 ms. No
  new message and no "updated" row.
- **Empty:** `rows` or `metric` with nothing shows its `empty` sentence in muted footnote. With no `empty` sentence the
  block is left out.
- **Error:** a block that fails checks shows its `fallback`. A missing image shows a panel tile with a `photo`
  symbol and its alt. A Work section that can't refresh keeps its last good blocks and adds "Couldn't refresh · 2h
  ago"; tapping retries.
- **Stale:** a Work section declares `fresh_for` (1h, 1d, 1w). Past that, its right side reads "as of 9:40". Nothing
  is dimmed. An invited person's panel is stale whenever her Work has been closed past `fresh_for`; it refreshes when
  she opens Work, so she may see the old "as of" for a moment first.
- **Answered or expired:** `choice` and `form` fold to one line. If `until` has passed, or a newer block with the same
  `id` arrives, the block folds to "No longer needed".
- **Dark mode:** roles only. Agents never pass colours, so there is nothing to invert.
- **Motion:** none on arrival beyond the message's own. Press uses `Motion.press`; fold uses `Motion.layout`.

### 2.4 The shaped Work page

**The fixed frame, which nobody can change:** the compact bar (Crew, Feed, Work) and the bottom dock; **Your turn**,
always first whenever something is waiting (a person can't move, hide or rename it: that is the attention rule); and
the footer "Not shown: N agent runs without you · N small chats".

**The shaped area, below Your turn:** sections the person adds, orders, renames and removes.

| Section kind | Shows | Source |
|---|---|---|
| **Project** (the default; one per project you're in) | That project's topics: 6 rows, then "N topics ›". The header opens the project page | Host |
| **Topic** | One pinned topic as a row, plus its newest result block | Host + the topic's agent |
| **Panel** | Up to 4 live read-only blocks that one agent keeps up to date ("Spend this month", "Today") | One agent. The owner's panels refresh on a routine with `fresh_for`; an invited person's only when she opens Work, at most once per `fresh_for` |
| **Filter** | A saved cut of topics: "Waiting on CircleWe", "Done this week", "With Jasmine" | Host |
| **Page** | A pinned page (an artifact) as a row with its thumbnail | Host |

**By hand:** long-press a section title for a stock menu (Move up, Move down, Rename, Remove). The same menu has "Edit
sections", a stock `List` in edit mode. The end of the list says "Ask in the box below to add a section." New
sections only come by asking, so the page keeps no permanent "+" chrome.

**By asking** (in the Work dock, or in any chat or room):
1. The person writes the request: "put this month's spend above Peace Guardian, every morning".
2. The agent that owns the data answers in that chat with a **Work preview**. The Work dock routes to the agent
   named, else the one whose data it is, else product-lead. The preview is one message: a line of text, then the
   section drawn with live blocks on a panel card. Under it: where it goes and how it updates ("finance · every
   morning"). Two buttons: **Add to Work** (ink) and **Not now**. A typed reply under "Change something?" revises the
   preview in place (same `id`).
3. On Add, the Work page changes and the message folds to "Added Spend this month to Work · 9:41 · Undo". Remove,
   rename and reorder by asking work the same way: the preview shows the page after the change as a short list of
   section titles with the moved one marked.
4. While the agent works there is no step row and no "editing your page" line, only the typing dots. Nothing changes
   on anyone's page until the person taps.

The page is the person's own. An agent can only propose a change.

**Kai's Work (example):**

```
Crew  Feed  [Work]                                   (compact bar)
Your turn                                            fixed
  coder      Migrations run once · • Ship tonight or Monday?     40m
  coder      Retire Python · • Merge #1146?  3 of 7 parts        25m
  video      Iced coffee reel · • Lo-fi or acoustic?             12m
Spend this month            finance · as of 7:00     panel
  [metric] $412 Claude · 64% of week · 3 asks
  [chart bars] by agent: coder, video, architect, designer, devops
心安衛士                                 6 topics ›  project
Kith                                   9 topics ›  project
CI and main                 devops · as of 9:12      panel
  [metric] main green 6 h · queue 3 PRs · ios job 23 min (bad, "slower")
Today                       personal · as of 7:43    panel
  [rows] 10:00 Jasmine call · 14:30 dentist · 485 lodging check
Not in a project                       3 topics ›  filter
Not shown: 12 agent runs without you · 4 small chats
[ Ask about your work…                           ]   dock
```

**Jasmine's Work (example).** She is an invited person with designer, product-lead, sound and video (can work) and
whos-kai (can ask). She can't use coder or architect.

```
Crew  Feed  [Work]
Your turn                                            fixed
  video      5 Dec demo · • Subtitles: 中文 or 中文 + English?    1h
心安衛士                                 3 topics ›  project (only topics she's in)
Demo countdown         product-lead · as of 8:00     panel (she asked for it)
  [progress] 4 of 6 ready for 5 Dec
  [rows] Subtitles (yours) · Intro cut · Voice-over
Reels for 心安衛士           video · as of Sun        panel
  [image wide] Long Reef reel, 17 s
[ Ask about your work…                           ]
```

**The difference comes from grants, not from layout:**
- Her project section counts and lists only the topics she is part of (`memberFeed`'s basis). "N topics" is her number.
- "Add a section" and the routing offer only agents shared with her. No Spend, no CI, no Kai-wide filters, no "With …"
  filter for people she can't see. An ask for coder data gets "coder isn't shared with you. Kai can add it."
- A panel is her run on Kai's agent and counts toward her limit for that agent; the preview says so in one muted line
  ("Updates every morning · uses your video allowance"). A can-ask agent (whos-kai) may fill a panel from what it can
  read, and it changes nothing outside her page.
- Her layout is hers. Kai doesn't see or edit it. He sees the panels' runs only in Usage, as today.
- A `link` to anything she can't reach is dropped, so a panel can't leak a Kai-only topic.
- No footer about agent runs: she has none that happen without her.

### 2.5 Prototype screens to add

To Kith Playable (`agents/designer/files/kith/proto/index.html`), with their own screen ids:
- `work-shaped`: Kai's Work above, with live long-press menus. Replaces `work` as the default once agreed.
- `work-jas`: Jasmine's Work, reached from the Jasmine side (`~/Workspace/design/kith/real/jasmine.html`).
- `c-personal-shape`: Kai asks "add today's calendar to Work": the Work preview message, the Add tap, the folded line
  with Undo, and the page with the new section.
- `blocks`: a reference board of each of the 10 blocks in chat, room, Feed and Work (where allowed), light and dark,
  Dynamic Type at default and AX3, plus each fallback. It is also the spec board for coder. Source:
  `~/Workspace/design/kith/dynamic-ui/` (gen.py to board.html), rendered through the taste-check before it is shown.

## 3. Architecture (the architect)

```mermaid
flowchart LR
  subgraph Mac["Kai's Mac"]
    run["agent run, owner token or her token"]
    core["core, core.db: work_pages, proposals, validator, default layouts"]
    host["host, serve.db: entries, posts, panel blocks, section sources"]
  end
  subgraph Apps["iOS, desktop, web"]
    r["native block renderers in a fixed native frame"]
  end
  run -- "post_blocks, feed_post, panel_put on the host run socket" --> host
  run -- "propose_section to the core, owner.sock or run.sock" --> core
  host -- "work_pages.get for the person" --> core
  host -- "blocks, sections resolved as the viewer, through the relay" --> r
  r -- "blockAnswer, pageAccept, pageUndo, pageEdit" --> host
```

### 3.1 Where blocks and layouts live

**Blocks in messages live in the host, inside the row they belong to.** Entries and Feed posts are in serve.db, and
blocks are part of those rows, so they need no store of their own.

- **Chat and room entries.** An `agent` entry gets `data.blocks = {v, blocks: [Block]}` next to `data.text`. The host
  always sets `text` to the twin: the message's own text followed by each block's `fallback`. The host adds `agent`,
  `topic`, `updated` and `answered`.
- **Updating in place.** When the same agent in the same topic sends a block with an `id` it already used, the host
  updates the earlier entry and bumps its rev instead of writing a new one. A `choice` or `form` that a newer send
  replaced folds to "No longer needed". To make that hold, an answer carries the rev of the block it answers.
- **Feed posts.** The owner's `Post.attachment` gets a new form `{type: "blocks", block}` holding one block of
  `image`, `metric`, `chart`, `rows`, `choice` or `link`. An invited person's `MemberPost` gets an optional `block?`.
- **Limits** are the per-place limits of 2.2 and 2.3, checked by the validator on write and again by each renderer
  when it draws. Also: no nesting, and at most 32 KiB serialized per message, under the run socket's 64 KiB line. A
  message over a limit gets an error the agent reads in its own turn; the host never cuts silently.

**Work layouts live in the core, in core.db.** The core is the authority for people and grants, so a revoke, undo,
remove or rename changes a person's layout in the same transaction (`core/runtime/src/authority/revoke.rs`:
`person_suspend`, `person_remove`, `person_rename`). `kith work show|propose|undo` also works from the CLI with no host
running.

```
work_pages(person TEXT PRIMARY KEY, rev INT, doc JSON, prev JSON, by TEXT, at INT, held INT)
work_proposals(person TEXT, id TEXT, agent TEXT, chat TEXT, entry TEXT, based_on INT, op JSON, state TEXT, at INT)
   -- state: open | added | declined | replaced | void
```

- `doc` holds the shaped area only: `{sections: [{id, kind, title, args, agent?, fresh_for?}]}`. The frame is never in
  `doc`. `prev` keeps the doc from before the last change, so Undo needs nothing else.
- `person` is the person's first id, the id room stays are written under, so a rename moves nothing. The owner's layout
  is keyed by the owner's person id.
- **No row means the default layout:** one `project` section per project the person is in, from a template shipped with
  the CLI (`core/kernel/layouts/work.json`). A CLI release changes the default on every phone without TestFlight.
- **Panel blocks live in the host**, in a serve.db table `panels(person, section, agent, blocks, rev, updated,
  fresh_for)`. The host shows a panel only while a live section in the core's doc names it, and deletes panels that no
  section names on every read and at host start, so a removed section leaves nothing behind.
- **Each Mac keeps its own layouts; the cloud gets no copy.** The cloud only carries host answers through the relay, as
  today. Jasmine's layout lives on the owner's Mac she is invited to.
- **One layout per Mac now, open to one shared layout later** (Kai: "one layout per max, but will move to one shared
  in future"). The sync is not designed here. What keeps it open: `work_pages` is keyed by person id, not by Mac; `doc`
  is Mac-independent, with no Mac-local ids or paths in sections (an agent, project or topic is named by its id, and a
  section whose source isn't on this Mac draws nothing, as a refused section does); `rev` and `prev` are usable as the
  base of a later merge; panel blocks stay in the host, so they never need to move.
- **Other pages** (You, an agent's page, a project page) are laid out by the host in phase 3 from
  `core/kernel/layouts/<slot>.json`. People can't change them until a design for that exists.

### 3.2 Contract and versioning

**A fourth contract, `serve/contract/blocks/contract.json`**, beside the cloud, host and kernel contracts
(`serve/contract/README.md` gets a row). It defines the 10 block types and their fields; the closed lists (`lead`
kinds, about 24 icon names, `link` targets, `form` field kinds, tones, chart kinds, image ratios); the places (`chat`,
`room`, `feed`, `section`, `page`) with their limits; and `Section` with its kinds. The host contract uses these types
by name: `MemberPost.block?`, `WorkPage`, `WorkProposal`, and the new methods. `Entry.data` stays `json`.

`serve/contract/gen.mjs` gets one new form, a tagged union `{ "union": "type", "variants": {...}, "unknown":
"fallback" }`, and writes three files: `apps/ios/Kit/Sources/KithKit/Models/Blocks.gen.swift`,
`apps/desktop/src/shared/blocks-contract.gen.ts` and `core/kernel/src/blocks/gen.rs` (the host already depends on
`kith-kernel`, `serve/host/Cargo.toml`, so core and host share one copy). Each carries `CONTRACT_SHA256`, and CI runs
`gen.mjs --check`.

**How things degrade.** A renderer draws the `fallback` as a `body` text block, with no warning, when it doesn't know
the type, doesn't know the version, or the block fails a check. An unknown field is ignored. An unknown enum value
reads as the enum's `unknown` (for a chart kind, one the app knows; if no safe reading exists, `fallback`). Nothing a
renderer meets is an error.

**Old app builds:** they ignore `data.blocks` and draw `text`, the twin. A Feed attachment they don't know shows as a
plain card (contract `Post` doc). They never call the Work layout methods, so they keep today's native Work. The host
keeps every method it has now; contract changes are additive only.

**Ships by a CLI or host release, no TestFlight:** new default layouts, new section sources (host code), anything
agents make, new combinations of existing blocks, wording and order.

**Still needs TestFlight:** a new block type or a new field a renderer must draw; a new `lead` kind or icon name, a
new `link` target or form field kind; a new section kind; the frame and navigation; design tokens; renderer fixes.
The closed lists are what to grow carefully, since each addition costs one build.

### 3.3 How an agent writes

**Messages.** One new kith MCP tool, `post_blocks`, plus the verb `kith blocks post` for tools that run as a child of
a run. It works like `feed_post`: `core/kernel/src/permit/blocks.rs` builds the line and sends `postBlocks` on the host
run socket with the run's own token. The host picks chat and author from the token (owner token: the run's session;
her token: her own chat; a room person's token: the room, as `room_source` in `serve/host/src/feed/agent.rs` does).
`feed_post` gets a `block` argument. The validator in `core/kernel/src/blocks/` runs in the tool so the agent sees its
error in the same turn, and again in the host; the host's check counts. Beyond the limits the host also refuses
`choice` options that copy the host cards' words, icons off the list, remote images, and a `form` field asking for a
secret.

**Panels.** A panel section names one agent. That agent fills it with `panel_put {section, blocks}`, sent as `panelPut`
on the host run socket. The host accepts it only if the token's person owns the layout, the token's agent is the
section's agent, and the section is live in the core's doc. A run can therefore fill only panels that the person it
runs for asked that agent to keep. A room person's token and a bot guest's token are refused, because they stand for
several people or none.

**Changing the Work page by asking.** A run never writes a live layout. It proposes:
1. The agent calls `propose_section {op: add|remove|rename|move, section, place, id?}` (MCP tool, or `kith work
   propose`). An owner run goes to the core over `owner.sock`, only for the owner's layout. Her run goes over the core
   run socket as `run.workPropose` (a row in `core/api/src/table/runs.rs`); the core takes the person from the token
   (`core/runtime/src/runs.rs`), so it can only be for her. A room person's run and a bot guest's run are refused.
2. The core checks that the doc is valid, a panel's agent is one she may use now, a project, topic or filter is one she
   can see, and a person filter names only people she can see. It stores the proposal with `based_on` set to the live
   rev. A proposal that reuses an `id` replaces the earlier open one, which is how "Change something?" revises in place.
3. The host posts the **Work preview** into the run's chat. It is a host card, like a permission card, not an agent
   block, because it changes her page; the agent can't make or copy it. It shows the section drawn as her, where it
   goes and how it updates, and **Add to Work** / **Not now**.
4. **Add** calls `pageAccept {proposal, rev}`. In one transaction the core applies it only if the proposal is still
   open, `based_on` equals the live rev, and the person is not held. It moves the live doc to `prev` and writes the
   new one. **Undo** calls `pageUndo {rev}`, which restores `prev` only if `rev` is still the live one.
5. Her hand edits are `pageEdit {rev, op}` (move up, move down, rename, remove). They check the rev and use no
   proposal.

### 3.4 Answers, links and access

The only interactive blocks are `choice` and `form`; `link` and a row's `open` are links. Agents can't add new kinds of
action.

- **An answer is the person's own message.** The app sends `blockAnswer {entryId, blockId, rev, picks? | values?}`. The
  host reads the stored block, checks `rev` is current and the block isn't answered or past `until`, checks the picks
  and values against the declared options and fields, writes the answer text ("You picked Ship tonight", or the form's
  labels and values), and sends it with the same `guard` and handler as `send` in the conversation the block lives in
  (for a Feed `choice`, the post's source chat or room). Then it marks the block answered. The app never names a method
  or a chat.
- **Links are checked per viewer.** Before an answer leaves the host, `shape` (`serve/host/src/api/roles.rs`) resolves
  each `link` target and each row's `open` for the viewer. A topic, project, page, agent, person or file she can't
  reach is removed, never sent greyed out. Opening a link calls only existing methods (`thread`, `history`,
  `agentCard`), each with its own guard.
- **Host sections are resolved as the viewer.** `project`, `topic`, `filter` and `page` sections are built in
  `serve/host/src/blocks/sections.rs`. They call the same handlers the apps call, through `guard` and `shape`, as that
  person. A section that is refused or can't be read draws nothing (fails closed).

**Rules that must stay true:**
- **B1, never wider.** Whatever a viewer sees in a section or link is what the method behind it answers her now. An
  answer is a `send` she could make herself, guarded when it runs.
- **B2, the client names no method.** `blockAnswer` carries ids and values only; the host builds the message from the
  stored block.
- **B3, data, not code.** No expressions, conditions, scripts, colours, sizes, remote content or deep links outside the
  `link` targets.
- **B4, her page changes only by her tap.** Add, Undo or the long-press menu. A run writes proposals only, and only for
  the person its token names. Nobody else sees or edits her layout.
- **B5, a revoke ends reach.** `person_suspend` holds her layout and open proposals: she can't read the page, nothing
  can write it, nothing can be accepted. An undo of the revoke gives back exactly the layout and proposals she had.
  `person_remove` deletes them and the host's sweep drops her panels. Every core write and accept checks "not held"
  inside its own transaction. A stale panel (one whose section is gone) is deleted on read.
- **B6, unknown things degrade.** An unknown type, a failed check or an unknown field becomes `fallback` or is ignored.
  The text twin is always there.

**Effects on the existing property checks** (how they test it stays coder's call):

| Property | What changes |
|---|---|
| invitee-access (`guard`, `member_may`, `MEMBER_METHODS`, `shape`, `event_for` in `roles.rs`) | New member methods `blockAnswer`, `workPage`, `pageAccept`, `pageDecline`, `pageUndo`, `pageEdit`, each in the contract with its reason. New properties: a section resolved for her is a subset of what the direct member call answers her; link shaping drops every target she can't reach; `blockAnswer` passes exactly when `send` with the built text would. `MemberPost.block`, `history` and `thread` drop links per viewer. A `workChanged {rev}` event goes only to the layout's person |
| revoke-access (TLA+: `person_suspend`, undo, remove; models in `verification/revoke/`) | New rows: page read, `pageAccept`, `panelPut` and `blockAnswer` after a suspend change nothing; an undo restores layout and open proposals exactly; a proposal from a run whose token is older than the revoke is refused in the core's transaction |
| run-tokens (`runs.rs`, `runsock.rs`, `runtools.rs`) | `run.workPropose`: the person comes from the token; room persons and bot guests are refused. `panelPut` and `postBlocks` on the host socket: same scopes as `feedPost`, plus panel ownership (person and agent of the section) |
| agent rename (`core/kernel/src/rename`) | `work_pages` section `agent` fields, `work_proposals.agent` and `panels.agent` join the things a rename re-keys |
| new: `verification/work-page/WorkPage.tla` | Actions: propose, revise by `id`, add (rev CAS), decline, undo, hand edit, `panelPut` against removing a section, block update in place against `blockAnswer`, suspend, undo of the suspend, remove, agent rename. Must hold: nothing applies over a newer rev; nothing applies while held; the undo of a revoke restores exactly; an answer never lands on a replaced block. It passes before phase 4 is marked `proposed` |

### 3.5 Desktop and web

`apps/desktop/src/renderer` serves both desktop and web, so there are two renderers: one React renderer in
`apps/desktop/src/renderer/blocks/` over `blocks-contract.gen.ts`, and one SwiftUI renderer in
`apps/ios/Kit/Sources/KithUI/Blocks/` over `Blocks.gen.swift`. They share no code. They share fixtures in
`serve/contract/blocks/fixtures/`: one per block type and place, each with the twin text it should give; `unknown/`
holds a type, field and enum value from a newer contract, and `compat/` holds older shapes. Every side's tests decode
all of them, and the host's validator test checks the twins. The designer's `blocks` board is the visual spec, and a
debug-only gallery screen in each app draws every fixture to compare against it.

### 3.6 Risks

- **Look-alike UI.** Agent content dressed as a permission card or a Work preview. Host cards are never blocks, the
  validator refuses their words, and every block sits under the agent's own name.
- **Confused deputy.** A block making her app act as her. B2 and the rev check hold it: an answer is a visible message
  of hers, built by the host.
- **Prompt-injected proposals.** A proposal from her run can be steered by text others sent. It only rearranges what
  she can already reach (B1), and she taps Add on a preview drawn as her.
- **Silent spend.** Panels refresh on her allowance; settled: an invited person's panels refresh only when she opens Work.
- **Two kinds of card.** Rich cards stay until the host sends blocks for them as well. Then callers move first and the
  per-type renderers are deleted after.

## 4. Phases

Phases 1 to 3 are ready for a detailed design. Phase 4 has state that depends on order (propose, revise, add, undo,
hand edit, revoke, undo of a revoke, rename), so it gets its model first. Each package starts with the designer's
prototype and `blocks` board.

### Phase 1a: the block contract and the validator
Files: `serve/contract/blocks/contract.json` with `fixtures/`, `unknown/`, `compat/`; `serve/contract/gen.mjs` (union
form) and `serve/contract/README.md`; generated `core/kernel/src/blocks/gen.rs`, `Blocks.gen.swift`,
`blocks-contract.gen.ts`; `core/kernel/src/blocks/{mod,validate,twin}.rs`; CI `gen.mjs --check`.
- [ ] Every fixture decodes on all three sides.
- [ ] An unknown type, field or enum value degrades as B6.
- [ ] The validator refuses each limit, a remote image, an icon off the list, a secret form field and host-card words.
- [ ] The validator writes `fallback` and the twin the same way every time.

### Phase 1b: the renderers (one TestFlight build)
Files: `apps/ios/Kit/Sources/KithUI/Blocks/*.swift`; `apps/desktop/src/renderer/blocks/*.tsx`; a debug-only gallery
screen in each app; `docs/design/DESIGN.md` "Reply cards become blocks" (designer).
- [ ] Every fixture draws in each place, light and dark, at default size and AX3, matching the `blocks` board.
- [ ] An unknown block draws its fallback.
- [ ] No fixture content is reachable outside `#if DEBUG`.

### Phase 2a: blocks in chat and rooms
Files: `core/kernel/src/permit/{blocks.rs,mcp.rs}` and the `kith blocks post` verb; `serve/host/src/runauth.rs`
(`postBlocks`), `serve/host/src/blocks/{mod,answer}.rs`, the entry write and update-by-`id` in
`serve/host/src/chat/`, `serve/host/src/api/roles.rs` (`blockAnswer` in `guard`, links in `shape`); `blockAnswer` in
`serve/contract/host/contract.json`; `ChatRows` on iOS and desktop.
- [ ] An owner run's blocks draw on the phone.
- [ ] An older build and Telegram show the twin.
- [ ] A resent `id` updates the block in place; an answer to a replaced block is refused.
- [ ] A `choice` tap appears as her own message.
- [ ] Her run posts only into her own chat.
- [ ] The invitee-access and run-tokens rows pass.

### Phase 2b: the Feed
Files: `serve/host/src/feed/agent.rs` and `core/kernel/src/permit/feed.rs` (`block` argument);
`serve/host/src/feed/member.rs` and `MemberPost.block?`.
- [ ] A post shows one block from the allowed six.
- [ ] Jasmine sees it only for her seated rooms, with links resolved for her.
- [ ] A Feed `choice` answer lands in the post's source conversation.

### Phase 3: Work and other pages laid out by the host
Files: `core/kernel/layouts/{work,you,agent,project}.json`; core.db `work_pages` and the `work.get` row
(`core/api/src/table/work.rs`, new); `serve/host/src/blocks/sections.rs`, the host method `workPage` and the
`workChanged` event; the shaped area of Work inside the fixed frame on iOS and desktop. This builds on the Work page
work already under way by other managers; it adds the shaped area and does not redo the frame.
- [ ] A default layout changed in a CLI release shows on the phone with no app update.
- [ ] Jasmine's Work lists only her topics and projects.
- [ ] A section that is refused draws nothing.
- [ ] Old builds keep today's native Work.

### Phase 4: people shape their own Work page
Before the build: `WorkPage.tla` passes and the revoke-access rows are added.
Files: core rows `work.propose`, `accept`, `decline`, `undo`, `edit` and `run.workPropose`; `revoke.rs`
(`person_suspend`, `person_remove`, undo of a revoke) and the agent-rename re-key list; kernel `kith work` verbs and
the `propose_section` and `panel_put` tools; host `panels` table and `panelPut`, the Work preview card, and
`pageAccept`, `pageDecline`, `pageUndo`, `pageEdit`; apps: the preview card, the long-press menu and the list for
editing sections.
- [ ] Jasmine asks for "Demo countdown", sees the preview drawn as her, taps Add, the section appears and its panel
  fills.
- [ ] Undo puts the page back.
- [ ] A proposal for another person is refused, and so is a panel for an agent she lacks.
- [ ] After a revoke her Work shows nothing and Add is refused.
- [ ] The undo of the revoke brings back exactly her sections and open preview.
- [ ] A stale panel (section removed) is gone on the next read.
- [ ] A guest panel never refreshes while her Work is closed, and refreshes at most once per `fresh_for` when she opens it.

## 5. Settled and open decisions

Settled 2026-12-02 (Kai), in his words:

- settles 2026-12-02: tinted asks vs white options. Kai: "tinted". Asks keep the agent tint; the host applies the
  author's colour, the agent never chooses it (2.1, 2.2).
- settles 2026-12-02: panel refresh for invited people. Kai: "only when open". An invited person's panels refresh only
  when she opens Work, at most once per `fresh_for`; the owner's panels may refresh on a routine. She is never charged
  silently and no scheduled guest-run path is needed.
- settles 2026-12-02: layouts in core.db or serve.db. Kai: "yes" (core.db). The core shares the transaction with a
  revoke, and `kith work` stays CLI-first.
- settles 2026-12-02: DESIGN.md's rule "the host builds every card; agents send nothing new". Kai: "YES", reverse it for
  blocks. Host-only cards (Approval, Access, Key, Command, Draft) stay host-built. The designer edits DESIGN.md in
  phase 1b.
- settles 2026-12-02: Kai's Work across several Macs. Kai: "one layout per max, but will move to one shared in
  future". One layout per Mac now, with the design kept open to one shared layout (3.1).

Still open:

- open: should an agent send blocks as a fenced part of its final text, for engines without the kith MCP? (rec: no,
  the tool only, until an engine needs it.)
- open: the two inputs differ in small ways. The architect lists Work preview as a host card; the designer calls it an
  agent's message with "live blocks". This plan follows the architect (host card, section drawn as the viewer), since
  it changes her page and must not be copyable by an agent. (rec: confirm with the designer when the preview is drawn.)
- open: the phase-4 model name and place. The architect names `WorkPage.tla`; no model with that name exists at main,
  and `verification/` is organised per property. (rec: `verification/work-page/WorkPage.tla`.)
