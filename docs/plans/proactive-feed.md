# Proactive Feed

Status: design agreed 2026-12-08, **partly built** (checked against the code 2027-01-02). Built: P0 blocks for the Feed (#1762), P1 a post's blocks and no-op re-posts (#1935), P2 an agent reads and ends its own topics (#1953), and the drawing part of P4 (#1930; weather, checklist and message blocks still show as plain text). Not built: ticks (P3), the New tag and the rest of P4, phone notifications for a topic (P1b), personal's brief (P5), watches (P6). Designer leads the UX (kith:designer); architect owns the host and core side (kith:architect). Published mock: https://claude.ai/artifact/AGwU6WWpdK5SJkzh8oQ8Bk

Kai: "I hope the personal agent could be smart enough to push what should be in feed to me automatically. For example, the trip is on Wed, so tomorrow, I receive a feed about what to bring, weather in some UI in feed, a checklist, the current itinerary and what's still TBD, the Airbnb reply (if I wrote a message earlier)" and "which would make the agent feels active instead of passively waiting me to command."

The principle: the agent notices what is coming up, what changed and what is still undone, and brings it to Feed before it is asked, on its own cadence, without spam. Each topic gets one post that is updated in place. The worked example is the Tasmania trip (Wed 9 to Sat 12 Dec, JQ719 SYD-HBA 06:00): the day before, the morning of, and after a reply from the host arrives.

## Design (designer)


Kai: "I hope the personal agent could be smart enough to push what should be in feed to me automatically ... which
would make the agent feel active instead of passively waiting for me to command."

The agent notices what is coming up, what changed and what is still undone, and brings it to Kai in Feed before he
asks. One post per topic, updated in place. It speaks only when something changes or comes due. iPhone first. The
Mac app has no Feed tab, so on the Mac these updates show only in the agent's chat.

Mocks (390 pt phone, 2x), worked example: the Tasmania trip, Wed 9 to Sat 12 Dec, JQ719 SYD-HBA 06:00.
- [`phones-light.jpg`](../design/mocks/proactive-feed/phones-light.jpg), [`phones-dark.jpg`](../design/mocks/proactive-feed/phones-dark.jpg): the day before (Tue 8:00), the morning of (Wed 4:20), after the host's reply (Wed 11:20)
- [`lifecycle-light.jpg`](../design/mocks/proactive-feed/lifecycle-light.jpg), [`lifecycle-dark.jpg`](../design/mocks/proactive-feed/lifecycle-dark.jpg): when it speaks (cadence), a tick, the folded post, the trip-over post

All four are in docs/design/mocks/proactive-feed/. The generator is
`~/Workspace/design/kith/proactive-feed/gen.py`. The flight, booking ref and weather are real (personal's trip
brief of 8 Dec). Sarah, the Airbnb and her reply are made up to show the reply moment.

### The topic post
- It is the shipped Feed post (FeedCard) and nothing more: face 40, name and time, bold title, one or two lines,
  one attachment, then heart and reply.
- **Time:** the first post shows its time ("8:00"). After an update it shows "updated 4:20". An update moves the
  post to the top of Feed, because Feed is ordered by `updatedAt`.
- **Title:** the topic's name ("Tasmania · Wed 9 – Sat 12 Dec"). It stays the same across updates.
- **Line:** the agent's one or two sentences about what matters now, or what changed ("Sarah replied: you can check
  in from 1 pm."). It is rewritten on every update. This line is also the push text.
- **Attachment: the brief.** One frame (PageCardShell: radius 12, 1 pt line ring, page background) holds **up to 3
  blocks**, split by hairlines. Its last row is always "Whole trip · N to decide ›". That row opens the topic's
  page (the trip brief page), never more Feed.
- The agent picks the 3 blocks that matter **now**, and the order changes over the trip:
  - day before: weather, pack, still to decide
  - morning of: this morning, what's left to pack, weather
  - after a reply: the reply, still to decide, today
- Each block has a small label (`.caption`: the name in semibold ink, then a muted count, e.g. "Pack · 1 of 5
  packed"). These labels are inside the attachment, not Feed sections.
- **What changed since you last saw it:** a block that changed since Kai's last view gets the DESIGN.md `New` tag
  beside its label and moves to the top of the frame. Changed values crossfade (`Motion.fade`). The tag goes once
  the post has been on screen for about 1 s. There is no "what changed" list and no diff view.

**Why one frame with up to 3 blocks, when DESIGN.md says one attachment.** Kai asked for weather, a checklist, the
itinerary, open items and the reply in one Feed briefing. Three posts about one trip would be noise, and they would
break "one post per topic". One framed attachment still reads as one post with one card, like a link preview. The
cap of 3 and the "Whole trip ›" row keep it a post, not a page. Ordinary posts keep one block. Only a **topic post**
(one with a topic fold key) gets the brief frame.

**Risk.** A brief with 3 blocks is about two thirds of the screen tall. Kai turned down big picture cards in Feed on
23 Nov ("too much"). Two things keep it small: the post folds once seen with nothing due (below), and a topic has
only one post.

### The blocks (new and reused)
- **weather (new):** 1-5 days of `day`, `sky` (closed list: sun, partSun, cloud, drizzle, rain, storm, wind, fog,
  snow; SF Symbols sun.max, cloud.sun, cloud, cloud.drizzle, cloud.rain, cloud.bolt, wind, cloud.fog, snowflake),
  `hi`, `lo`, `rain` (%).
  - Equal columns, no tiles.
  - Day in `.caption` semibold, symbol 24 in ink, "15° 8°" with the low in muted, then a drop + rain %.
  - Rain at 50% or more turns ink semibold; colour is never the only signal.
  - Label: the place.
- **checklist (new):** 1-8 items of `id`, `label`, `sub`?, `done`.
  - 3-4 show in Feed, then "N more ›".
  - Each row: a 22 pt round tick (1.5 pt faint ring), label `.subheadline` medium, sub `.footnote` muted.
  - **Ticked:** an ink disc with a check in the background colour, and the label goes muted. No strikethrough.
  - A tick fills at once (optimistic) and goes back to the agent. No chat message, no toast.
  - On the agent's next update, ticked items drop out and the label counts them ("3 of 5 packed").
  - Untick works the same way. VoiceOver: a toggle, "Rain jacket, not packed".
- **rows with a time lead (reused):** the itinerary ("This morning", "Today").
  - JetBrains Mono time column; the next item's time is ink semibold.
  - An optional trail ("in 29 min").
  - New optional `group` per item: a day label, shown once each time it changes (for whole-trip views).
- **rows as open items (reused):** "Still to decide".
  - Lead `icon` circle.dashed on a panel tile. A settled item shows a positive check tile and its answer as the sub
    line ("From 1 pm · Sarah, 11:18") until the next update.
  - A deadline is the trail. Within 24 h it gets the `waiting` tone (ink dot + "by tonight").
- **message (new):** one reply from someone outside Kith, with `from`, `role`?, `service`?, `at`, `yours`? (Kai's
  earlier message, one line), `text` (up to 280 characters), `open`? (the source thread).
  - Header: a sky disc 28, name semibold, role muted, time on the right.
  - Kai's own line uses the reply quote (2 pt faint rule, "You, Mon" semibold), then the reply in Body.
  - No Reply button. Kai answers through the post's reply bubble, which talks to the agent. A send-as-Kai goes
    through the host's Draft card.
- Allowed in the brief frame: weather, checklist, rows, message, metric, image, link. Never form, facts, progress or
  choice. Choice stays a single-attachment post, so a question never hides inside a brief.

### When it speaks (cadence)
- The agent posts when something **changes** or **comes due**: an event within 2 days, a reply in a thread Kai
  wrote in, a deadline within 24 h, or a forecast that changes the packing list. A run that finds nothing new writes
  nothing, and the post keeps its place.
- **Loud or quiet:** at most 2 notifications a day per topic. Anything due within 3 h always notifies (the 4:20
  flight morning). Other updates move the post to the top silently. Quiet hours are 22:00-07:00, except for things
  due before 09:00.
- A tick never makes a post or a notification.

### How it folds and ends
- **Seen, nothing due:** once Kai has seen the current version and nothing in it is due within 24 h, the post shows
  only its title, its line and one row: "Tasmania brief · seen 9:10 · nothing new ›". It sinks by time, and the
  next change opens it again.
- **Ended:** after the topic's end (the trip's return flight lands), the agent writes a last update: "Back from
  Tasmania", one line, at most one leftover checklist item (Leave Sarah a review). After that the post never
  updates. It leaves Feed a day later and stays in the agent's chat and the topic.
- Hide (long-press) stays as it is. It hides the topic's post for good, and later updates don't bring it back.

### Decisions for Kai
1. **Brief size:** one post with up to 3 parts plus "Whole trip ›" (rec) / one part per post / only a preview of the
   trip page (what runs today).
2. **How often it buzzes:** at most 2 a day per topic, plus anything due within 3 h (rec) / every update / never
   (Feed only).
3. **A tick:** quietly tells personal, no chat line (rec) / also says "Packed rain jacket" in the chat / stays on the
   phone only.
4. **Quiet hours:** 22:00-07:00 except things due before 9:00 (rec) / strict, nothing at night.
5. **What it may bring up on its own:** only topics it already holds, such as trips in your calendar and email and
   threads you started (rec) / anything it notices.

### What this needs from the backend (architect's side)
- A Feed post keyed by topic (fold key). Updates replace it in place and bump `updatedAt`. A run with no change makes
  no update.
- A `brief` attachment: up to 3 blocks plus an open-target row, checked by the core blocks validator. A new Feed place.
- New block types `weather`, `checklist` and `message`, and `rows.group` (core/blocks schema, gen for Rust and Swift).
- Checklist tick round trip: `blockAnswer {post, block, item, done}`. Optimistic in the app, stored in the topic's
  state, read by the agent's next run, never a chat message.
- Per-viewer seen state: the version seen and a hash per block, so the app can show New and fold a stale post.
- Loudness: a notification budget per topic, quiet hours, the due-within-3 h exception, and the post line as the
  push text.
- Topic end: `ends_at`, a last update, leaving Feed a day later. Hide stays sticky for later updates.
- Wakes that make it proactive: a calendar event within N days, an email reply in a thread Kai wrote in, a deadline
  within 24 h, and a forecast change.

## Backend (architect)

architect, 2026-12-08, read at origin/main e50640f19. Status: **sketch**. P0-P2 have no order-dependent state beyond
what `put_post`'s one transaction already orders, so they can be agreed as written. P3 (ticks) and P6 (watches) each
owe a TLA+ model before they are `proposed` (section 6). UX is designer's (blocks, card, tick feel); this file is only
what the host and core must do and what must stay true.

Kai, 2026-12-08: "the trip is on Wed, so tomorrow, I receive a feed about what to bring, weather in some UI in feed, a
checklist, the current itinerary and what's still TBD, the Airbnb reply" ... "feels active instead of passively waiting".

### 0. What already exists (so most of this is small)

| Need | Already in origin/main |
|---|---|
| One post per topic, updated in place | `feed_post` with `fold` = slug: key `tool:<agent>:<fold>` (`feed/fold.rs` `key`), the newer write replaces the card (`fold.rs` `tool`), keeps id, like, note (`replaced`). Room runs get a room-hashed fold (`feed/agent.rs` `room_fold`). |
| Author and audience from the token | `runauth.rs` `feedPost` arm: owner run, or a room person's run; never another guest. `feed/agent.rs` `source_chat` refuses an invitee's chat. |
| Daily cap on new cards | `feed/agent.rs` `DAILY_CAP` 12 (owner), `ROOM_DAILY_CAP` 5. A fold that replaces is free. |
| Scheduled runs onto the Feed | `run_outbox.rs` `feed_posts` -> `feed::host::run_post` (fold `routine:<agent>:job:<job>`), owner only (`host.rs` `write_of` drops a `person`). |
| Blocks + validator | `core/blocks` (ten types; places `glance`, `page`, `ask`; no `feed`), used by core pages (`core/runtime/src/pages/fill.rs`). |
| A person's action reaching the agent without a turn | Like: `feed/like.rs` writes one line to the agent's `memory/feedback.md`. |
| Cheap clocks | Schedules in core (`schedule.runNow`, at most once per slot, busy without taking the key: schedule-fire skill); service steps on the host's 10-minute timer (`core/kernel/src/steps`, `serve/host/src/steps.rs`). |

Gaps: no Feed place, no blocks attachment, every tool re-post bumps the card even when nothing changed (each
`feedPost` gets a fresh `fact_id`, `fold.rs` `tool` replaces when `fact_id` differs), updates of a topic are uncapped,
no way for a run to read its own topics, no person state on a post, no end of a topic. Feed posts send no push today
(`remote/push.rs` kinds are Done, NeedsInput, Failed), so "quiet hours" is only about when jobs run.

### 1. Blocks in the Feed

**Shape.** One attachment type, a stack: `{"type": "blocks", "blocks": [Block...], "twin": "<plain text>"}`.
A news brief is a stack of one `rows` block. This replaces the `{type: "block"}` single shape from this morning's
news-in-feed review: one shape, not two (news-in-feed has no PR yet, so nothing to migrate).

**Place `feed`** in `serve/contract/blocks/contract.json` (generated into `core/blocks/src/gen.rs`, Swift, TS):
- `max_blocks`: 8 stored. The card draws the first few (designer picks the number; `shown` rows 3); "See all" opens the
  post's own detail view with the whole stack. The host stores and validates all of them, the app decides what the card
  shows.
- Types: `text`, `rows`, `facts`, `metric`, `progress`, `link`, `image` (Feed-safe: no `chart` unless designer wants
  it), plus `checklist` (new, below). No `choice`/`form` in v1: answers are a decision path (later, via cards).
- New type `checklist`: `{title?, items: [{id, text, done?, note?}]}`, item `id` required and unique in the block,
  2..20 items. It is the one interactive type. Weather, itinerary, still-to-decide and the message snippet map onto
  `facts` / `rows` / `text` / `link` unless designer asks for a new type; each new type is a contract change in three
  renderers, so add them only when an existing one truly can't draw it.

**Validation where.** `feed/fold.rs` `check_attachment` gets a `blocks` arm that calls
`kith_blocks::validate(Place::Feed, blocks)` (the host gains the `kith-blocks` dependency); the stored stack is the
validator's normalized output and its twin (`kith_blocks::twin_all`), never the raw request. Words guard included.
- An agent's `feed_post` with bad blocks is refused with the validator's reasons (the agent can fix and retry).
- A host-made stack (news from `run_outbox.rs`) that fails is posted without the attachment: the post is never lost.
- `line` stays non-empty (the brief's lead, else the twin's first line): older apps and `memberFeed` show title + line.
- Unknown attachment `type` on older apps already falls back to a plain card.

**Run socket.** `feedPost` takes `blocks` (a JSON array) as well as today's args; at most one of file, url, number,
blocks. `runauth.rs` checks it is an array and the whole request stays under `MAX_REQUEST` (64 KiB); the 4 KiB
`MAX_ARG_LEN` stays for the string args. `kith feed post --blocks <file.json>` and the MCP tool schema in
`core/kernel/src/permit/feed.rs` pass it through.

**Members and rooms.** `memberFeed`'s `face()` sends no attachment (`feed/member.rs`), so invitees see title + line
only: no change. A room run's post may not carry `blocks` in v1 (as it may not carry a file or a PR,
`feed/agent.rs`), so nothing interactive is ever drawn from a room turn.

### 2. One post per topic, updated in place

**Key.** The existing `fold` slug is the topic id (`[a-z0-9-]{1,40}`); key `tool:<agent>:<topic>`, agent from the
token. No new key scheme. The agent picks the slug (`trip-taipei-2026-12`), and reads its open topics before writing
(section 3) so a later run reuses it instead of starting a twin.

**Write rules** (all inside `Store::put_post`'s transaction, `fold.rs` stays pure):
1. **Content hash.** The row stores `content_hash` = hash of (kind, title, line, normalized attachment without person
   marks). A topic write whose hash equals the row's is a no-op: no rev, no event, no bump, answer "Already on the
   Feed: nothing changed." This is the no-spam rule; it also fixes today's identical re-post bump.
2. **Newest wins** as today (`fact_at` >= the row's), plus an optional `basis` (the topic's content rev the run read):
   a write whose `basis` is older than the row's current content rev is refused ("the topic changed since you read
   it: read again"). Without `basis` it is today's last-writer-wins. Needed when two runs of one agent (the morning job
   and a chat) touch the same topic.
3. **End.** `kith feed end --topic X` (`feedEnd` on the run socket), or `until` on a write (the host ends it then, on
   the next read or write of the row, no timer). An ended topic stays in the Feed's history, takes no ticks, and is
   not listed as open. A write to an ended topic starts a new life: `life` + 1 on the same row, old person marks no
   longer apply (they are keyed by life).
4. **Hidden.** Today `replaced` un-hides on every content change. For a topic that is spam: a hidden topic stays
   hidden through its updates and comes back only on a new life. (Product call for Kai, section 7.)

Rows: `posts` gains `content_hash`, `content_rev`, `life`, `ended_at`, `until_at` (migration in `serve/host/src/store`).

### 3. Person state back to the agent (ticks)

**Store.** `post_marks(post_id, life, block_id, item_id, done, mark_rev, at)` in serve.db, next to `posts`. Written by
a new owner method `feedTick {id, life, block, item, done}` (`serve/host/src/api/feed.rs`, contract `who: owner`), in
one transaction that takes the shared rev, as `hidePost` and `likePost` do: the post's rev moves, `updated_at` does
not (a tick never moves the card to the top), and the post event goes out with the marks overlaid. Refused for an
ended topic, a stale `life`, or an item id the current stack doesn't have.

**Not a member or bot method.** `feedTick` and `feedTopics` join the `roles_props.rs` list of feed methods that must
never be member or bot methods. No turn starts on a tick.

**How the agent reads it.** `feedTopics` on the owner run socket (`kith feed topics [--json]`): the calling agent's own
`tool:<agent>:*` rows that are open or ended in the last 14 days, each with topic, title, `content_rev`, `life`, hidden,
liked, the stack with marks overlaid, and `mark_rev`. Agent-scoped by the token: never another agent's topics. The
brief job (section 4) reads it first, every run. Ticks are not written to memory (unlike likes): they are short-lived
state, not taste.

**Merging a write with ticks.** A shown item's `done` = the person's mark when one exists, else the agent's `done`.
An agent write may override a person's mark only if its `basis` mark rev is at or after that mark (it read the tick).
So: Kai ticks "passport", a run composed before the tick rewrites the list, the tick stays; a run that read the tick and
says "packed" sets it for real. Items the new stack no longer has lose their marks. This is order-dependent: model
owed (section 6, FeedMarks).

**Later:** a `choice` in a Feed post that wakes the agent goes through the existing card answer path (a wake), not
through marks. Not in this plan.

### 4. Proactivity: who decides what to push, and when

**v1, the brief job (no new daemon).** An ordinary schedule in the agent's `jobs.json`, e.g. personal at 07:00 and
18:00, whose prompt follows a role skill (`proactive-brief`, builder's lane): gather what is coming up (calendar for the
next 3 days), what changed (replies on threads Kai wrote in, new mail on watched threads), what is undone (open
checklist items from `kith feed topics`, still-to-decide items); then for each topic do one of create, update, end, or
nothing. The host's rules (content hash, per-topic cap, new-card cap, owner-only) make "post only on change" true even
when the run is sloppy. Cost is bounded by the job's slots times its per-run budget (the job's `model` and `effort`,
`schedules/fire.rs`); personal's brief job runs on a small model.

**Later (P6), the watch.** For things that must not wait for 18:00 (the Airbnb reply): a role declares
`watch: {mail-replies: tools/PROG ARGS}` in capabilities.yaml. The host's steps timer (10 minutes) runs it like a step
(no model, pinned snapshot, fixed env, granted service secret only), it prints a short digest (ids, not content). The
host keeps the last digest per (agent, watch); on a change it calls `schedule.runNow` for the named brief job. Busy
means try next tick (schedule-fire's busy answer takes no key). The digest is saved only after run-now accepted, so a
crash or busy loses no change. At most 4 watch-started runs per watch per day. Cost is bounded by changes, not by time.

**What must stay true**
- F1 No double post: one row per (agent, topic); an unchanged stack is a no-op; a repeat fact id is a no-op (today).
- F2 Only the owner's Feed: a proactive post comes only from an owner run (`OwnerAsk`); a job run for a person lands in
  that person's chat, never the Feed (`host.rs` `write_of`), so a revoked person never gets a post: schedule-fire
  already refuses a revoked person's slot, and invitees see faces only.
- F3 Bounded: new cards 12/day/agent, updates 6/day/topic, brief-job slots fixed, watch runs 4/day/watch.
- F4 A person's tick is never undone by a write composed before it (FeedMarks).
- F5 A tick of an ended life never shows on a new life.
- F6 A watch change is never lost to a crash or a busy job, and never starts two runs of one slot (Watch, plus the
  schedule-fire skill re-run).
- F7 Never touch the 07:20 morning-feed run: nothing here changes the routine fold or the outbox path for existing
  args, and nothing is installed before that run's verdict.


## Where they differ

The designer and the architect agreed on the direction and disagreed on four details. These are settled here.

- **Attachment shape.** The designer calls it a `brief` (up to 3 blocks plus an open row). The architect calls it `{type: "blocks", blocks: [...], twin}`, storing up to 8 with the first few shown. Settled: one shape, `blocks`. The host stores up to 8. The card shows up to 3, then the "Whole trip · N to decide ›" row.
- **Block types.** The designer needs `weather`, `checklist`, `message` and a `group` field on `rows`. The architect's P0 had only `checklist`. Settled: P0 adds all three new types plus `rows.group`.
- **Push notifications.** The designer suggests a budget (2 a day per topic, plus anything due within 3 h). The architect said no pushes in v1. Settled by Kai, 2026-12-08: "Feeds could be sometimes make a notification". The designer's budget is in v1: a topic post may notify, at most 2 notifications a day per topic plus anything due within 3 h, respecting quiet hours (22:00-07:00, except things due before 9:00). The host needs a per-topic notify count, and uses the post's line as the push text.
- **Seen state and the New tag.** The designer wants a per-viewer seen hash per block. The architect has a content hash for no-op updates. Settled: P1 stores the per-block hash, and the New tag and folding are P4 (app side), reading that hash.

## Open decisions for Kai

Defaults are listed first, marked (rec).

1. **Topic post size:** up to 3 parts then "Whole trip ›" (rec) / one part per post / only a preview of the trip page (what runs today).
2. **Phone buzz on update:** settled by Kai, 2026-12-08: "Feeds could be sometimes make a notification". Rule: at most 2 notifications a day per topic, plus anything due within 3 h, respecting quiet hours (22:00-07:00, except things due before 9:00). Not open.
3. **A tick:** personal learns it quietly on its next run, with no chat line and no new run; it may untick only after it saw the tick (rec) / also says "Packed rain jacket" in the chat / stays on the phone only.
4. **Reacting to news (e.g. the Airbnb reply):** next brief run, morning and evening (rec) / a watch within about 10 minutes, with a run per change.
5. **What it brings up unasked:** only topics it already holds, such as trips in calendar and email and threads Kai started (rec); quiet hours 22:00-07:00 except things due before 9:00; a hidden topic stays hidden when updated.

The architect's calls from the sketch, for the same review:


6. A hidden topic: stays hidden through its updates (recommended), or comes back whenever it changes (today's rule)?
7. A ticked item the agent later says is not done (e.g. the booking fell through): the agent may untick only after
   it has seen Kai's tick (recommended), or the agent's word always wins?
8. Urgent changes (the Airbnb reply): wait for the next brief slot (v1, recommended), or a watch that runs the agent
   within ~10 minutes (P6, costs a run per change, up to 4 a day)?
9. Should a changed topic ever notify the phone? Today Feed posts never push (recommended: not in v1).

## Packages (architect)

| # | Package | Files | Model check |
|---|---|---|---|
| P0 | Feed place + `checklist` type (after designer's block list) | `serve/contract/blocks/contract.json`, `serve/contract/gen.mjs` outputs (`core/blocks/src/gen.rs`, Swift, TS), `core/blocks/src/kinds.rs`, fixtures and tests | none |
| P1 | `blocks` attachment + content hash + topic cap | `serve/host/Cargo.toml` (kith-blocks), `feed/fold.rs` (blocks arm, hash no-op), `feed/agent.rs` (`blocks` arg, cap), `store/posts.rs` + migration, `runauth.rs` `feedPost`, `core/kernel/src/permit/feed.rs` (+ MCP schema); news-in-feed's host path uses the same arm | none (one tx); invitee-access rows unchanged, re-run |
| P2 | Topics read, end, life, `basis` | `runauth.rs` (`feedTopics`, `feedEnd`), `feed/agent.rs`, `store/posts.rs`, `core/kernel/src/permit/feed.rs` (`kith feed topics|end`) | invitee-access (new run-socket methods stay owner-run only) |
| P3 | Ticks | `store/posts.rs` (`post_marks`), `api/feed.rs` (`feedTick`), `serve/contract/host/contract.json`, `roles_props.rs` list, `Post::json` overlay | **FeedMarks.tla before proposed**; invitee-access |
| P4a/b | Apps: draw Feed stacks, ticks, detail view | iOS Kit + Feed views; desktop renderer blocks (designer's spec) | none |
| P5 | personal's brief job + `proactive-brief` skill | personal role (builder), `kith schedule add` | none; only after the morning-feed verdict |
| P6 | Watches | `core/kernel/src/steps` (`watch:` parse), `serve/host/src/steps.rs` (digest store, run-now) | **Watch.tla before proposed**; schedule-fire skill re-run (new `runNow` caller) |

P1b (small, after P1): per-topic notification budget. The host keeps a per-topic notify count (2 a day, due-within-3 h exception, quiet hours 22:00-07:00 except due before 9:00) and sends the post's line as the push text. Model check: none.

P1 and P2 can run in parallel after P0. P4 needs P1 (render) and P3 (ticks). P5 is useful after P1 and P2 alone (a
read-only trip card); ticks follow with P3.


## Models owed (architect)

- **FeedMarks** (before P3): actors person (tick, untick), agent runs (read topics at a rev, write with basis), end,
  new life, two runs of one agent. Must hold F4, F5, and "an agent that read a tick can set the item".
- **Watch** (before P6): timer tick, digest change, runNow accepted / busy / crash between save and call, job running.
  Must hold F6 and at most one run per slot.

