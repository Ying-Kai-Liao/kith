---
name: Kith app
description: Your crew of agents on your phone and Mac. Stock Apple underneath, a thin Kith layer on top.
colors:
  bg: "#FFFFFF"
  ink: "#14161B"
  muted: "#6B7280"
  muted-on-sky: "#4B5160"
  line: "#ECEDF2"
  panel: "#F6F6FA"
  accent: "#6A45F2"
  accent-dark: "#B49CFF"
  attention: "#936000"
  attention-bg: "#FFF1DC"
  positive: "#178357"
  negative: "#C93450"
  night: "#14161B"
typography:
  agent-name:
    fontFamily: "Nunito, SF Pro Rounded, sans-serif"
    fontSize: "16px"
    fontWeight: 800
    lineHeight: 1.2
  top-bar:
    fontFamily: "Inter, SF Pro Text, sans-serif"
    fontSize: "16px"
    fontWeight: 600
  body:
    fontFamily: "Inter, SF Pro Text, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.45
  secondary:
    fontFamily: "Inter, SF Pro Text, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  label:
    fontFamily: "Inter, SF Pro Text, sans-serif"
    fontSize: "11px"
    fontWeight: 700
    letterSpacing: "0.06em"
  code:
    fontFamily: "JetBrains Mono, SF Mono, monospace"
    fontSize: "12px"
    fontWeight: 400
rounded:
  chip: "999px"
  row-tool: "10px"
  card: "18px"
  sheet: "36px"
  glass-pill: "28px"
spacing:
  gutter: "16px"
  row-v: "9px"
  stack: "10px"
components:
  bot-avatar:
    size: "48px"
  bot-avatar-small:
    size: "24px"
  chat-box:
    backgroundColor: "rgba(255,255,255,0.58)"
    textColor: "{colors.ink}"
    rounded: "{rounded.glass-pill}"
    height: "54px"
  top-button:
    backgroundColor: "rgba(255,255,255,0.58)"
    rounded: "{rounded.chip}"
    size: "42px"
  decision-card:
    rounded: "{rounded.card}"
    padding: "12px"
  card-report:
    backgroundColor: "{colors.panel}"
    rounded: "14px"
    padding: "11px 12px"
  card-folded:
    backgroundColor: "{colors.panel}"
    rounded: "{rounded.chip}"
    padding: "6px 11px"
  tool-row:
    backgroundColor: "{colors.panel}"
    rounded: "{rounded.row-tool}"
    height: "44px"
  button-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.bg}"
    rounded: "12px"
    padding: "9px 13px"
  button-secondary:
    backgroundColor: "{colors.bg}"
    textColor: "{colors.ink}"
    rounded: "12px"
    padding: "9px 13px"
  you-tag:
    backgroundColor: "{colors.attention-bg}"
    textColor: "{colors.attention}"
    rounded: "{rounded.chip}"
---

> Source: `~/Workspace/design/kith/app-style/DESIGN.md` (the designer's folder), draft v5, copied 2026-10-27. The designer owns this spec: do not edit it here, changes come from the designer and are re-copied.
> Only change from the source: image names point at `docs/design/mocks/...`; boards added since v2 (`now`, `news`, `ring2`, `ring3`, `replies`, `access`, `morecards`) and `search` ship as `.jpg`, downscaled to 1600 px to keep the repo light.
> Boards named below but not copied (`agent-sheet.png`, `call-dark.png`, `call.png`, `home-v3.png`, `home-v4.png`, `mac-call.png`, `mac-main.png`, `mac-settings.png`, `rooms.png`, `settings.png`) stay in the designer's folder. The sky images are in the apps (iOS `Sky.xcassets`, desktop `renderer/assets/sky`).
> The text below is verbatim, including its mentions of the previous design by its old name.
> 2026-11-30: designer added the Page style section here and in the source; the source and this copy have drifted since 1 Nov, so re-copy section by section, not wholesale.
> 2026-12-02: designer added the Blocks section (docs/plans/dynamic-ui.md P1) and reworded the host-builds-every-card rule in Reply cards, Don'ts and Open; the board is `docs/design/mocks/blocks.jpg`.
> Terminal threads (continue anywhere): ~/Workspace/design/kith/app-style/continue-anywhere/spec.md. Feature mapping and build order: `feature-inventory.md`.

# Design System: Kith app

status: draft v5, 2026-10-27 (v5 settles Kai's taste picks: the words agent and bot, Automatic crew order, the night-1 sky, Draft card A; v4 replaces threads with flat chats + handoff and topic cards, the Board sections, news cards and context on tap; v3 added reply cards: the card set, commands, access and keys; v2 added homes for the 14 unplaced features, Mac layout, dark roles), from Kai's decisions (decisions.md, designer lines of 2026-10-23 and 10-24).
Boards: `docs/design/mocks/now.jpg` (rooms, handoff + topic cards, Board), `docs/design/mocks/news.jpg`, `docs/design/mocks/ring2.jpg` + `docs/design/mocks/ring3.jpg` (context), `home-v4.png` (home), `home-v3.png` (routing, call, colour sheet), `docs/design/mocks/system.png` (components), `docs/design/mocks/replies.jpg` + `docs/design/mocks/access.jpg` (reply cards).
Brand source: branding's `brand/` (BRAND.md, brand.tokens.json, living-bots/LAYERS.md). Brand wins where they disagree.

## Overview
Kith is your crew of agents, and the app is where you talk to them. It is **stock iOS 26 underneath** (lists, menus,
sheets, swipe actions, SF Symbols, Liquid Glass) with a **thin Kith layer** on top: the living crew, a morning sky,
a handful of own components, Nunito for agent names. It keeps what already works and adds rather than reacts.

Four ideas carry it:
1. **The bottom is for talking.** Only the chat box lives there; + inside it adds files and images.
2. **One crew, not machines.** Agents run on whichever Mac they live on. Machines appear only when they matter.
3. **A chat is a chat; work shows as cards.** Rooms are flat chats. Work handed to another agent shows as a handoff
   card where it was asked; a smaller purpose becomes a topic card only when you split it off.
4. **The bots are the colour.** The page is white with a real sky at the top; colour comes from the crew.

**Words** (Kai, 2026-10-27): Kith's own crew are **agents** in every piece of UI copy ("New agent", "Share access
to video"). **Bot** means only an outside bot someone brings in (Grok, Muse, a Codex bot): bots are invited, never
made ("Invite a bot", beside "Invite a person"). In this file "bot" also names the drawn face (Bot avatar); that is a
component name, never copy.

## Colors
- Ground: white. On home, a real morning sky (clouds with warm peach edges, `sky/sky-3.png`) fills the top and
  fades to pure white by mid-screen; it stays still while the list scrolls over it. Agent chats keep a short strip of the same sky behind their top bar. Other screens are plain white.
- Ink `#14161B` for text and primary buttons. Muted `#6B7280` (on the sky: `#4B5160`).
- Accent violet `#6A45F2` sparingly: selected states, links. "Needs you" is a small ink count badge (18 pt, white Inter 11 bold, tabular figures: how many questions wait on you) + the question in ink (no amber pill, no `you` tag). The Board tab carries the total (16 pt badge). Green and red
  only for results (tests passed, errors), always with a word.
- Bot colours: each bot has a default pair; the user picks from **presets** (branding's palette), as **gradient or
  plain**. No free colour wheel. The bot body is recoloured through its tint layer; eyes never change. A tinted
  surface (decision card) uses the bot's pair at low strength.
- Dark mode: night `#14161B` ground; the home sky and the chat strip become the same clouds at night (`sky/night-1.png` with faint stars; chat strip `sky/header-night.png`, day `sky/header-day.png`). Bubbles #2C303A (you) / #1E2129 (agent), glass dark. Board: `docs/design/mocks/dark.png` (stale: it still shows the cube, the YOU pill, violet and no call button; the rules in this file win).
  Dark roles come from branding's `brand.dark.tokens.json`: bg night `#14161B`, panel coal `#1E2129`, ink white, muted
  `#B4BAC4`, line slate `#2C303A`, accent `#B49CFF`, positive `#4CC38A`, negative `#FF7A8E`. The needs-you count badge
  inverts (white, night figures). Glass dark = coal at 60% with blur and a 1 px white edge at 8%. Night sky asset:
  `night-1` (Kai kept it, 2026-10-27).

## Typography
- Agent names: Nunito 800, 16. The only place Nunito appears in the app UI.
- Top bar text: Inter 600, 16. **No large titles, no display titles anywhere.**
- Body Inter 15/1.45, secondary 13, labels 11 bold tracked, code and numbers JetBrains Mono 12.
- All text follows Dynamic Type; Inter can fall back to SF Pro.

## Layout
- **Home / Board**: top = your profile picture (left; until a photo is set, a piece of sky: a cloud from the Kith sky over a dawn, clear or dusk tone, seeded per account, no letter), Chat | Board switch (centre), new-chat (right). Middle = crew list.
  Bottom = the chat box (+ for files and images, field, mic) with a round call button to its right, floating glass; while you type the call button slides away and the box takes the full width (back when the text is cleared). No tab bar, no search bar, no title, no machine name.
- **Chat** list (formerly Crew until 2026-11-30; code identifiers such as `CrewRow`, `CrewOrder` and `views/crew/` keep the old name): one row per **room**, sorted needs-you → working → recent. A room is any place people talk: your 1:1
  with an agent, a team room (teammates + one default agent), a group (several agents + people, @names route). Your 1:1
  with coder and the room you share with Mia are two rows ("coder with Mia"). Agent row = bot (48, no tile), Nunito name,
  time or state, one sentence of status. Team row = the agent's face with the teammate's sky patch on its lower-left
  (working dots keep lower-right). Group row = two bots on the diagonal + one sky patch, name in Inter 600 so it never
  reads as an agent. A teammate sees an agent's row only when they're a member of it. Long-press: pin, colour, sleep,
  share. Board: `docs/design/mocks/crewteams.png` (A).
- **Chat order**: pinned rooms sit on top in your own drag order (as in Messages), always. Below them the order is
  **Automatic** by default (Kai kept it, 2026-10-27): needs-you, working, recent; inside a group the stored manual order breaks ties. Settings >
  Chat order: Automatic | Manual. Manual keeps today's behaviour exactly (your drag order for everything, synced to the
  host); needs-you still shows by the count badge. Drag and Move up / Move down work on pinned rooms always and on all
  rooms in Manual; in Automatic, dragging an unpinned row onto the pinned area pins it. Never re-sort while a finger or
  pointer is on the list; apply the new order when it is released or the list reappears.
- **Board**: Needs you, Working, Done today. Handoff (and topic) cards sit in the section of their state, each under
  its room's name (Inter 600 13, muted), answerable right there; plain sessions keep their rows. Waits, Left off cards
  and decisions stay below as today. Only rooms you're in; work in other rooms reaches you as a card in the room that
  sent it. Projects as label filters wait for slice 4. Swipe sideways from Chat. Board: `docs/design/mocks/now.jpg` (3).
- **Agent chat**: the home sky shows behind the top bar and fades out by ~170 pt (day: sky-3; night: the night sky). Top = back, bot + name, phone + ••• pair. A flat chat:
  bubbles, tool rows, reply cards, handoff and topic cards in time order. Bottom = the chat box ("Tell coder…").
  The old connection subtitle becomes a status chip under the name when not Live. While the agent uses the computer,
  the subtitle reads "using the computer" with a `display` symbol; tapping it opens the screen view. ••• always has
  "Show the computer" when the agent has computer use.
- Gutter 16, row padding 9 vertical, thumb-zone actions in the bottom half, 44 pt minimum targets.

## Elevation & Depth
- Liquid Glass only for floating controls (top buttons, chat box, menus, sheets): translucent white, blur, a thin
  white edge. Content never sits in glass.
- Bots carry a soft drop shadow (0 2 4, 12% ink) so they sit on white or sky without a tile.
- Menus open with a light blur of the content behind.

## Shapes
Pills for glass controls and chips; 18 pt cards; 10 pt tool rows; 36 pt sheets. Bots have no frame, tile or mask.

## Components
### Bot avatar
The crew bot itself, 48 (list), 30 (top bar), 24 (in a chat), 84 (colour sheet). No background tile. States from
the living-bots motion spec: working (hop dots badge), needs you (looks up), idle, asleep (faded, eyes shut).
### Chat box (home)
Search, router and composer in one. Placeholder "Find or ask…". Empty: mic. Letters: the list above turns into results
in place (one ranked list while typing; scroll drops the keyboard and groups People, Groups, Agents, Topics), ending
with "Search the crew's memory" (slow, Mac-side, never per keystroke) and "Ask the crew". Rows open, the arrow sends:
grey while a match leads, ink once the text will be sent; Return reads "Open" or "Send" to match. Opening a result
lands on the matching message; Back returns to the results. Same on Board. Board: `docs/design/mocks/search.jpg` (A). A sentence: shows "Goes to: coder ·
new session" with two alternatives before sending; `@name` skips routing; `/` opens commands. Send always starts a
**new session**. + at its left attaches files or images (Photos, Camera, Files). The call button beside
the box (home and Board) calls the agent **directly**: the agent the box would route to, or pick one. In an agent chat the phone stays at the top right.
### Top controls
- Profile picture: same default for teammates in chats (agents have faces, people have sky). Stock menu: account
  row, Computers (each Mac and its health; pair, filter and order Macs; Show screen per Mac), Extensions (marketplace +
  Credentials, the sheet keeps its own computer switcher; `kith://plugins`), Usage (`kith://usage`), Settings
  (includes "Widgets & Live Activities", the old State tab galleries, unchanged inside). Desktop adds Support.
- Chat | Board: segmented glass switch.
- New chat (square.and.pencil, as in Messages): native menu: New agent (template or crew), Invite a person, Invite a bot, New group chat.
### Room chat (agent chat and group rooms)
A room is a purpose; its members (people and agents) belong to the room. The chat is flat: your bubble right, agent
bubbles left with the bot (24) and Nunito name, tool rows and cards under the reply that made them. No thread chips,
no per-message level (the thread chip is gone as of v4; `docs/design/mocks/threads2.png` is superseded). Long-press a message:
Reply, **Make a topic from here** ("This and the replies after it"), Copy, Correct this, Compact now (agent replies).
1:1 chats and group rooms work the same. Board: `docs/design/mocks/now.jpg` (1, 2, 4).
### Handoff card
When an agent hands work to another (`kith ask` today shows a Bash row there), one card sits under the message that
caused it and updates in place. Header: the two bots (18) "designer → lab" pair, title (Inter 600 13.5), time or state
on the right. States (`docs/design/mocks/now.jpg` 6, architect model-checks them before the coder brief):
- **Sent:** the brief and its limits as the agent wrote them ("Brief out · $3 cap · waiting for lab to start").
- **Working** (grey, reports): working dots, one live line, the **limits line** (see Context below).
- **Needs you** (tinted in the worker's pair): the question + buttons, answered on the card, in the room or on Board.
  After you answer, the question and your answer stay on the card as one line (white, radius 10) and it goes back to
  working.
- **Done:** the result in a line or two with mono facts, then it folds.
- **Folded:** one pill line like a folded reply card ("Jev accuracy test · 91% right", time).
- **Stopped:** "… · you stopped it", no red: stopping isn't a failure.
Tap opens what exists today (the worker's session); the peek sheet (brief, Stop, Join, box to the worker) is slice 3.
When the worker's result is a reply card, the card becomes the handoff's body.
### Topic card
> Superseded for content (2026-11-30): topics follow Kith Imported v52. They are born at a thread boundary and named
> by the agent, and Work lists them by project (decisions.md, designer 2026-11-30). The text below is the October
> model, kept for history.

A topic starts only when you split one off (long-press "Make a topic from here"), or when an agent suggests one and
you tap to accept. Nothing else starts a topic. The run folds into one card, titled with your words (rename allowed):
the two faces, latest line ("designer: Safe enough at 0.85."), "4 messages", time; needs-you rises onto the card
tinted. It opens the same way a handoff does. A topic never sits inside another topic; the room goes on as a chat
below it. Board: `docs/design/mocks/now.jpg` (4, 5).
### Place chip
Folder icon + project · subfolder: where a session runs, picked by the router so the agent loads the right context.
On the route card before sending (with a one-line reason and alternatives), in a handoff or topic card's header,
and in the open session. Tap → "Where coder works" sheet: Suggested (with reasons), Projects, Choose a folder…, Mac. Changing it
starts the session fresh in the new place. Unsure router = decision card with two places. Board: `docs/design/mocks/place.png`.
### Correct
How to tell an agent it got something wrong so it sticks (a reply fixes this session only). Main entry: long-press an
agent reply → "Correct this", prefilled. Also a small grey "Correct" beside the Call capsule in the agent sheet and
"Correct…" in the chat's ••• menu. One field, "What should coder do differently?"; Kith answers with a proposed-fix
card that names where it goes: a memory note (before → after), a learned skill the agent writes itself, or a move to
another project (restarts there). Apply / Edit / Cancel. Every correction lands in Memory history as "You · corrected"
with Undo. Project decisions are append-only: a wrong one gets a correcting line. Builder is for new agents, not fixes.
Board: `docs/design/mocks/context3.png` (B).
### Decision card
An agent's question as buttons, tinted with that agent's colours; permission prompts use the same card (Allow /
Deny / Always). Free text still works in the chat box. Answerable without opening the chat.
### Reply cards
Agents talk in text and use their tools as usual; when the answer is really a result, a choice, a number, a form, or
something only you can give, the host builds one card from this **closed set** out of what it already knows and the
app draws it natively (KithUI on iPhone and Mac; agents never draw a card, and a new card is a design decision). At
most one card per reply. **Blocks are the exception** (2026-12-02, Kai: "YES"): a template's flow fills blocks with
data through `kith page fill`, and Kith draws them (see Blocks). The agent picks values, never a look. The host-only
cards below (Approval, Access, Key, Command, Draft) stay host-built, and no block may copy them. The Plan card is
dropped (no steps); the other cards map onto blocks as Blocks lists. Boards: `docs/design/mocks/replies.jpg`,
`docs/design/mocks/access.jpg`; generators `replies_gen.py`, `access_gen.py`. Kai kept every card on both boards (2026-10-24).
- **One colour rule:** tinted in the agent's pair at low strength (the decision card's tint) = it waits on you; panel
  grey `#F6F6FA` = it is reporting. Inside a card: white groups (radius 12, hairline `#ECEDF2` rows), ink primary
  button, white secondary. Card radius 14, padding 11/12, title Inter 600 13.5.
- **Folds when done:** an answered or finished card shrinks to one pill line in the chat (DoneMark or a thumb,
  what happened, time): "Plan · 5 of 5 done", "You picked Morning sky", "Allowed Notion · library".
- **Done mark:** one `DoneMark` everywhere (KithUI/Components/DoneMark.swift): a plain line `checkmark`, semibold, `muted`, sized by the surrounding text, no circle, never green. A failure stays red. Green (`positive`, `added`) is only for diff + lines, signed deltas (+12%) and good-tone facts and metrics.
- **Text twin:** every card has a plain-text version for Telegram, Discord, Slack and notifications: numbered choices,
  pictures as photos, "reply 1 or 2". Anything the app can't read shows as its twin.
- **Plan** (report): title, "3 of 5" in mono, a 4 pt progress bar in the agent pair, steps updating in place (done =
  check, muted; now = spinner, semibold; next = ring, light). Replaces "done X" messages.
- **Result** (report): what came out with its actions: icon tile, title, mono facts (#172 · 3 files · +84 / −12), a
  green word for checks, one or two buttons (Open, Diff). Payload v2 draws the **Info** card (morecards.jpg panel 2): a title and its facts from the
  reply's heading and Key: value lines. Panel grey. Title Inter 600 13.5; one sub line 12.5 secondary ink `#3A3D45`
  (not muted), 1 pt under the title, 7 pt above the group. White group, rows min 38 pt, padding 10 / 10, hairline
  between rows; label column sized to the card's longest label (min 52, max ~40% of the card), 12 gap, label muted
  12.5, value ink 13, tabular figures on values only; a row with no label draws its value across both columns. Link
  row only if the reply had a link: address 12.5 secondary ink, plain arrow.up.right (11, faint `#B4B8C2`) at the
  right, never a boxed arrow. "Show as text" 8 pt under the group, bottom left: text.alignleft icon + 500 11.5 muted;
  same place on every card made from a reply. v1 (the mono facts above) still draws for old entries.
- **Options** (asks): two or three choices, a picture each (96 pt), name + one line; "Tap one, or say what to change".
- **Numbers** (report): one mono figure (26), one line of context, at most five ink bars with tabular figures, one row
  to go further. Never a dashboard.
- **Form** (asks): prefilled grouped rows (label 52 pt muted, value, chevron or up-down), Add / Not now.
- **Decision card** (asks): as above; unchanged.
- **Command** (asks): a command only you can run (password, browser sign-in, hardware key). Terminal icon + "Run this
  on your Mac", one line of why, the command in a white mono box with copy, "Mac · folder" line, Open terminal
  (primary) / Copy, "I'll carry on when it finishes." Owner only: a guest sees "Waiting for Kai".
- **Terminal in the card:** Open terminal turns the same card into a live terminal on that Mac (Face ID first on
  iPhone): night `#14161B` box, JetBrains Mono 11.5, the command typed but not run until Return; a key row (esc, tab,
  ctrl, up, down as drawn chevrons, Return in ink); expand icon for long output; the box placeholder reads "Type in
  the terminal…". Note under it: what you type goes to the Mac; the agent sees only the exit code and the last
  lines. On exit it folds to "You ran launchctl kickstart · exit 0". Flat in the chat, never a sheet or a page.
- **Access** (asks): "designer wants Notion" (service tile + name), one line of why, your accounts for that service
  as radio rows (name + whose), "Another account", "Only designer · until you take it back", Allow / Not now.
  Allow = `kith-auth grant <agent> <service> <profile>`.
- **Key** (asks): when the granted account has no key: key icon + "Notion key for library", where to get it, a
  secure field (ink 1.5 pt ring, dots, reveal eye), lock line "Saved to the Keychain on <Mac>. No agent ever reads
  it; <service>'s tool gets it when it runs.", Save key / Where do I find it? Save = `kith-auth set`. The value never
  enters the chat, the transcript or any agent's context. Its text twin says "Open Kith to add this key"; keys are
  never pasted into a chat.
- **News** (report; the Digest card for a routine's brief): built by code from the text the routine already sends
  with `kith-send`, no Jev, so it ships with the code-made cards. A message in the agent's flat chat; header = clock
  + routine name ("Morning brief · Sat 25 Oct", "every day 7:00"); rows = title (Inter 600 13.5), one line, source ·
  domain (muted 12), the whole row opens the link; three shown + "Show N more" (expanded shows all). Folds to one
  line after its day ("Morning brief · Fri · 6 items"), tap opens in place; opened items go quiet. On Board under
  Done today, never Needs you. Telegram keeps the text unchanged. **A rows** first; **B** link pictures (Apple link
  previews fetched by the app: first item wide, others small) after. Board: `docs/design/mocks/news.jpg`.
- **Draft** (asks; Kai picked A, 2026-10-27): a message the agent wrote for you to send. Jev-made, so it waits for
  real drafts and lab's rerun (build step 8). Tinted. Header = service tile + "Draft · Gmail"; a white group laid out
  as the letter itself (To and Subject rows, the body under them); Approve (primary) / Change / Not now inside the
  card, and one fixed line under the buttons: "Approve tells <agent> to send it as shown." No send icon, no service
  logo. Every word comes from the reply; a slot Jev isn't sure of is left out. Approve only sends a message as you
  (your bubble quotes the draft + "Approve"); the agent's own send follows as its tool row, and the card folds to
  "You approved <subject>". Show as text folds it back to the reply in place ("Shown as text · Show as card").
  Text twin: the draft, then "reply 1 to approve, 2 to change". Board: `docs/design/mocks/morecards.jpg` (A; B, answers as reply
  chips above the box, not taken).
- **Approval** (asks): today's permission card (Wants to run a command, mono command box, Mac · folder, Allow once /
  Always allow in <folder> / Deny in red), now tinted like every asking card. "Always allow" becomes a rule on the
  agent's Access tab.
### Tool row
One line per tool call, 44 pt: verb + object, result on the right in mono. Tap: stock sheet with command and output.
No terminal view anywhere, except the Command card's terminal (see Reply cards).
### Left off card
"Where we left off" for a sleeping session: what was done, next step, files/PRs. Only real fields; nothing invented.
Stays on Board below the state sections. (Was "Handoff card" before v4; that name now means the card above.)
### Context
How full an agent's context is, hidden until you ask (Kai, 2026-10-25). Ring: 2 pt ink arc on a 16% ink track, a
grey tick at the agent's compaction point (coder 40%), percent in JetBrains Mono beside it. Data per request from
the host's token log (`cost.db` hq_req: input + cache), so each reply shows the context it was written with.
- **Messages:** tap an agent reply = a line under its bottom-right (time, ring 13, "31% context"); tap again or scroll
  and it goes; the bubble doesn't change size. Long-press = the menu opens with a header: ring (26), "31% context",
  "62k of 200k · compacts at 40%", then Reply, Copy, Correct this, **Compact now**. Board: `docs/design/mocks/ring2.jpg` (A + C).
- **Cards:** a working handoff card carries one **limits line** under a hairline: budget bar + "$0.70 / $3", "12 / 30
  min", ring + "55%"; whichever is closest to its limit is the one to watch. Long-press any card = the same menu
  header, then Open, Compact now, Stop. Topic cards show no ring (no limits); done and folded cards none (the
  session is over). A handoff's ring is the worker's session, not the room's. Board: `docs/design/mocks/ring3.jpg` (D + B).
- Nowhere else: no ring in the top bar, the Chat list or Board rows. Compaction shows as a quiet line in the chat:
  "Compacted at 14:20 · a summary was kept".
### Status chips
Word + colour, never colour alone: Live, Catching up, Needs you, Mac unreachable, /urgent. Machine trouble shows as
one chip ("Mac mini busy, 1 queued"), one tap from Computers.
### Colour sheet
Preview of the bot, Gradient | Plain switch, preset swatches, Reset to default.
### Reactions
User content, so emoji are allowed here (the no-emoji rule is about icons). Chips under the message: panel pill,
emoji + count (Inter 13, tabular). Yours carries a 1 px ink outline, not the accent. The add-reaction control is an
SF Symbol (`face.smiling`). Quick set unchanged. Long-press (iOS), right-click and hover (Mac) as today.
### Call screen
Keep today's layout and behaviour; restyle only. Full-bleed sky (morning by day, night sky in dark mode), the
agent's bot large (160, no tile) with the mic-level ring in its colour pair, name in Nunito, state in Inter, timer and
"Voice by …" in mono 12, captions as plain You / agent lines (not bubbles), notice line in muted. Controls are round
glass buttons with SF Symbols; End is the stock red `phone.down.fill` (the one red that is not a result).
Incoming call (an agent calls you): same sky and bot, "is calling you", one glass line of why + room, Reply in chat /
In 10 min pills, Decline (stock red, left) / Accept (stock green, right); CallKit's system screen when locked. Boards:
`call.png`, `call-dark.png`.
### Agent sheet and Settings
Boards: `agent-sheet.png` / `-dark` (Details, Memory hq + plain, Settings, permission mode = Claude Code's six modes in
a stock menu, colour sheet). Tabs are Details | Memory | Access | Settings: **Access** (`docs/design/mocks/access.jpg`, column 6) lists
Accounts (service · profile, since when, Remove), Keys (name, Keychain · last used, opens its history), Always allowed
(rules from approvals, Remove), Asks before (the permission mode menu moves here from Settings) and People (who may
use this agent, mode, budget). Remove is one tap and maps to `kith-auth revoke` and `settings.png` / `-dark` (account, Computers with Show in Chat, People with guests,
long-press computer menu, Voice chat). Generators share `kit_gen.py` (tokens as CSS variables, light + dark).
### Computer screen
The remote screen view keeps all controls; they become glass pills over the screen, which stays edge to edge on
black. Entries: the chat subtitle while in use, ••• "Show the computer", Profile > Computers > a Mac, `kith://screen`.
### First run
Welcome, pairing and the restoring splash sit on the morning sky with the living crew as the hero. Copy, demo, sign-in
buttons and pairing steps unchanged. The welcome line is the one place text goes above body: Inter 600, 20, a
sentence, centred under the crew. Buttons: primary ink, secondary white. The restoring splash is the same scene as
the Chat loading state.
### Star prompt (Mac)
Today's behaviour (after setup, once more a week later, at most two asks) in a stock sheet: cube mark, one line,
Not now (secondary) / Star on GitHub (primary). Not added to iOS.
### Icons
SF Symbols in the app (phone.fill, square.and.pencil, plus, mic.fill, chevron.down/up, ellipsis, gearshape). Never emoji.

### Feed post taps
(2026-12-08) One target opens one place; nested targets win over the post. Post body = its chat at the source
message, centred, with the landed flash (also used by search and the reply-quote jump: the row washed in ink 8% light
/ white 14% dark, radius 12, hold 0.3 s, fade 1.4 s; never the violet tint). No entry = the agent's first message at
or after the post's fact time; gone = the chat's end + a 2.5 s capsule "This message is no longer here". Links in a
post's line: ink2 with a faint 1 pt underline; open in the claiming app, else Safari in Kith (claude.ai: Safari app).
Link attachment = the flat page card with arrow.up.right. Chevron = goes somewhere, none = expands here. Reply stays
in Feed, quotes the post, then "Sent to <agent> · Open ›" for 4 s. Spec: designer files/kith/feed-taps/design.md;
board ~/Workspace/design/kith/feed-taps/ (https://claude.ai/artifact/1qfpa6iAyPTvCs9jTJzv7Q).

## Mac
- **Each column is the phone screen it replaces.** Sidebar = Chat or Board; conversation pane = agent chat; inspector
  = agent sheet. Same components, same rules.
- **Sidebar** (resizable 260–420, collapses to the rail under 180): top = profile picture (left, under the traffic
  lights), Chat | Board switch, new-chat. A short morning sky at its top fading to white. List = rooms (Chat) or
  Board sections. Bottom = the dock at sidebar width: "Find or ask…" box + call, filtering the list in place as on the
  phone. Cmd+F focuses it; Cmd+1..9 open results; the old palette survives only for the collapsed rail.
- **Conversation pane**: agent chat exactly as on the phone (sky strip behind the top bar, picture + name opens the
  agent sheet, phone + ••• right, the flat chat, "Tell coder…" box at the bottom). No selection = the living crew empty
  state.
- **Inspector**: the agent sheet as the right panel (wide) or sheet (narrow), as today's Details panel.
- **Board** opens a card's session in the conversation pane. Chat/Board also from View menu (⌥⌘1 / ⌥⌘2) and a two-finger swipe
  on the sidebar.
- **Rail**: bots only (no tiles), profile picture at the top, new-chat, Extensions, update badge.
- Tray, native menus, Pair iPhone window: unchanged except labels.
- **Notch island**: keep every mode, shortcut and placement. It stays black (it extends the notch). Bots lose their
  tiles; the amber approval card becomes the decision card on dark (agent pair at low strength, Allow / Deny / Always);
  "Needs you" uses the inverted count badge. Done / stopped notices keep green / red, always with the word.
- **Website demo** (`/demo/desktop/`) follows the redesign: it is the same renderer, so it changes with each Mac PR;
  check it in each. It stays always-dark until Mac dark mode lands.

- Boards: `mac-main.png` (Chat + chat, inspector, rail + sheet, empty, Board, search), `mac-settings.png` (Profile
  menu, Settings as its own 860×600 window with pages), `mac-call.png` (call in the pane, output menu, incoming panel,
  unavailable); each with `-dark`. Generators `mac_kit.py`, `mac_*_gen.py`.
- **Settings** is a window (⌘,), not a sheet: sidebar of pages in iPhone order, plain ground, same cards.
- **Incoming call** on Mac: floating 340×430 panel top right over other apps, Decline / Accept only.

## Page style (from Extensions)
Added 2026-11-30 by designer. Kai: "I kinda like the style in current extension, can you use that style to build other
pages". The reference is the shipped iOS Extensions page: `apps/ios/Kit/Sources/KithUI/Marketplace/MarketplaceView.swift`
and `MarketRows.swift` (MarketSection, ItemGrid, AgentCard, MarketRow, SkeletonGrid, ServiceLogo). Reuse those
components; move them out of `Marketplace/` into shared KithUI when a second page uses them. This section covers **how
a page looks**. **What** a page shows (which rows, their words, order, topics, Work, Feed, chat) comes from Kith
Imported v52 (https://claude.ai/artifact/G6CT9TdFb8GGjK5KXfEHrn, source `~/Workspace/design/kith/real/`). Where this
file's older sections disagree with v52 on content, v52 wins.

### What the style is
An open, browsable page. Content sits straight on the white ground in titled sections, each item led by a picture
(logo, face, tile). Fills are one quiet grey, and the only colour comes from the content. The opposite of the
settings look (`CardSection`: an uppercase label over a filled group with hairlines).

- **Page:** `ScrollView` on `Palette.background`. One `VStack(alignment: .leading, spacing: 28)` of blocks. Padding
  20 vertical. Gutter **20 on iPhone**, 44 when the page is at least 700 pt wide (iPad, Mac sheet). Content max width
  980, centred. (Extensions uses 44 everywhere, which is tuned for the Mac sheet. On a 393 pt phone that leaves 305 pt
  of content, so the phone gets 20.)
- **Identity header** (hub pages only, see conflicts): a 32 pt badge or face, then the name in `.title2.weight(.semibold)`
  ink, with a context line under it in `.subheadline` secondary. The context line may be a menu (text + `chevron.down`
  in `.caption2` semibold). 10 pt between picture and text, 28 pt top padding. It scrolls with the page; it is not a
  navigation bar title. Optional **summary row** 16 pt under it: up to 3 logos or faces at 26 pt overlapping by 8, two
  lines ("3 installed" / "Connectors & skills" in `.caption`, secondary), `chevron.right` `.caption` semibold
  tertiary. Tapping it pushes a sub-page.
- **Section:** title in `.headline`, ink, sentence case, 4 pt leading inset, 12 pt to its content. No container,
  no hairline, no uppercase label. Optional right side (new, from v52's `.sec`): a muted count or "See all ›" on the
  title's baseline. A search changes the title: "Agents matching “x”".
- **Row** (`MarketRow`): `HStack(spacing: 14)`, 12 h / 10 v padding.
  - Picture 46 pt. Services use `ServiceLogo` (favicon on a white plate, corners 0.26 × size). Skills and actions use
    a panel tile (corner 12, SF Symbol 18 medium ink).
  - Title in `.body.weight(.medium)` ink, subtitle in `.subheadline` secondary, one line each.
  - One trailing slot, 60 pt wide: an action pill (`.subheadline` semibold ink, 16 × 7 padding, panel capsule:
    "Add", "New"), *or* a done mark (`DoneMark`: a plain line `checkmark`, icon only, muted, labelled for VoiceOver), *or* busy
    (`ThinkingOrb` 18).
  - The whole row opens the item's details. Pressed or hovered: panel fill at 60%, corner 16.
  - Rows lay out in `ItemGrid`: adaptive columns at least 300 wide, 10 between columns, 4 between rows. That gives one
    column on iPhone and two on iPad and Mac.
- **Card** (`AgentCard`): 128 pt wide. `VStack(spacing: 12)`: a picture, then the name (`.subheadline` semibold,
  1 line) and a status (`.caption` secondary, 1 line). Padding 18 v / 10 h. Fill: panel at 45% (80% hovered), corner
  18 continuous. Press: `PressScale`.
  - More items than fit: a horizontal `ScrollView` (no indicators) with a `LazyHStack` 10 apart, bled into the gutter
    (inner padding = gutter, outer = −gutter) so cards scroll edge to edge but start on the text edge.
  - Three or fewer items: they share the width equally and don't scroll.
- **Search** (catalogue pages only): a capsule 38 high with a panel fill. `magnifyingglass` in secondary, a plain field,
  14 h padding, 10 pt gaps, and a clear button (`xmark.circle.fill`, tertiary) while there's text. It filters every
  section in place as you type. Submit re-asks the sections that load from the host.
- **More:** show 10 cards or 12 rows, then a full-width secondary button "Load more <things>" that adds the same
  number again ("Loading…" while it fetches). Never infinite scroll.
- **Loading:** skeleton rows shaped like the real ones (46 pt tile, capsules 120 × 12 and 190 × 10) in panel colour,
  pulsing opacity 1 ↔ 0.5 every 0.9 s. Drive the pulse from `phaseAnimator` or `TimelineView`, never
  `.animation(.repeatForever, value:)` on a container: that repeats any layout change in the same transaction forever
  (the Spinner bug, 2026-11-28; `SkeletonGrid` today has the same shape of risk).
- **Empty and errors:** one secondary sentence in the section ("No connectors match “x”."). A page error is a
  `.footnote` line in danger above the footer.
- **Footer:** one `.footnote` tertiary sentence at the end saying where things come from or what isn't shown.
- **Sub-pages:** every page a row or card pushes is an inner page (next subsection). No `CardForm` or `CardSection`
  on a pushed page; they stay inside task sheets, for form fields.

#### Inner pages
One shell, `InnerPage(_ title, root:, back:, thing:, create:, picture:, context:, content:)` (KithUI/PageStyle), with the
optional slots chained on: `.summary { }`, `.actions { }`, `.alert { }`, `.menu { }`, `.trailing { }`. Board: You details
v5 and Routines v4 (Kai and kith:designer, 2026-12-08). This replaces the 12-07 shell: no bare Back, no create pill in the
header, no 20 pt gap.
- **Structure:** `PageScroll(top: 16) { IdentityHeader; summary; actions; alert; content }`, with `ScreenHeader` in
  `.safeAreaInset(.top)` on the page ground (52 pt, never grows with Dynamic Type) and `.hidesSystemNavigationBar()`.
  `.refreshable` on the page passes through. Chat, Feed and Work tab roots keep their own bars (sky only there).
- **Bar:** Back on the left, **no title** (the title lives in the header), and **at most one action** on the right,
  always a `BarButton` (32 pt panel circle, ink glyph, 44 pt hit area): `create:` is "+", `.menu` is "•••", Edit, or a
  busy `ThinkingOrb` through `.trailing`. A sheet's first page (`root: true`) drops Back and shows
  `BarButton("Close", "xmark", prominent: false)` as its one action. No text buttons, no accent.
- **Back names the page before it:** `back: "You"` draws "‹ You" (`BackButton(label:)`, 19 pt chevron + `.body`); if the
  label does not fit the bar it falls back to "Back", and VoiceOver reads "Back to You". With no `back:` it is the bare
  chevron (older pages, sheets inside sheets).
- **Order under the bar:** header 16 pt under the bar; then the summary line (`SummaryRow`, 16 pt under the title row:
  faces 26 pt overlapping 8, `.subheadline` semibold primary, " · warning" in attention, `.footnote` secondary; a
  chevron and a tap only when it has an `action`); then any problem alert (`PageAlert`, 20 pt down: panel block,
  attention icon, title and detail, the button under the text); then the action pills (`PagePillPair`, 20 pt down: two
  equal 44 pt capsules, ink primary and panel secondary); then the page's sections 28 apart; the red end button last.
- **Picture:** a page opened from a row uses that row's `TileIcon` at 36 pt. A page about one thing passes `thing: true`
  and a 64 pt picture 14 pt from the title: `TileIcon(systemName:, size: 64)` (radius 0.26 × size, glyph 28), a face, a logo
  or a sky. Title stays `.title2` semibold. `IdentityHeader`'s own default (picture gap 10, top 28) is unchanged for the
  hub pages that use it without a bar.
- **Context line:** `PageContextLine("This iPhone")`; `ComputerContextMenu` for one computer's data (one: the name; two
  or more: a menu, caller supplies `pick`); `PageStatus("Online", dot: .ok | .attention | .off)` for a thing's state (8 pt
  dot, 6 pt gap; attention turns the text attention colour too).
- **Sections and rows:** `PageSection(title, accessory:)` or `PageSection(title, picture:)` (a 26 pt face before the title)
  holding `PageGrid`; `PageFooter` closes. Navigation rows are `PageRow` (46 pt picture, one-line title and subtitle, one
  trailing slot: `.pill`, `.done`, `.busy`, `.text`, `.chevron`, `.external` for a link out). `PageRow(dot:)` puts a state
  dot before the subtitle; `dimmed:` makes the subtitle tertiary (a paused item). Spending rows are `PageMeterRow` (46 pt
  picture, title and value, 6 pt bar, detail; attention colour from 80%). A routine's time is `TimeTile` (46 or 64 pt).
  Control rows are `SettingRow`, `SettingToggleRow(subtitle:)`, `SettingMenuRow`. **Switches are ink** (`.kithInk`: ink
  track, ground-coloured knob), not green. The page's one create action is the bar "+", never a pill or an accent "+" row.
- **End button:** `PageEndButton(title, role: .destructive, confirm: (title:, message:, action:))`: a panel-filled 48 pt
  button, 20 pt above, danger text. Every red button asks first (a Kith dialog with the destructive choice and Cancel).
- **States:** loading is `PageSkeleton` under the section title (no spinner or "Loading…" row); empty is one
  `PageEmptyLine(text, hint:)` sentence with an optional `.footnote` hint; a page that failed is `PageErrorState(text,
  retry:)` (callout line, "Try again" pill at the right); an error inside one section is `PageErrorLine(text, retry:)`;
  offline is one `PageEmptyLine` under the header naming the Mac. Gutter is always `PageScroll`'s 20 pt.
- **Push or sheet:** push = going deeper (a thing's page, more of a list, settings), inside the person's current
  `NavigationStack` so swipe-back works. Sheet = a task that ends (create, edit, share, pick, confirm, sign in,
  install): `ModalHeader` plus close and a pinned full-width ink button. Hubs opened from a chat (agent, person,
  room info) are sheets whose root is `InnerPage(root: true)`; their sub-pages push inside. Never close a sheet to
  open another. One close control: `BarButton("Close", "xmark", prominent: false)`.
- **Text:** no pronouns for people; every row an old page had stays reachable; titles fit one line at 393 pt.

### Colour, type and motion
- **Colour:** monochrome chrome. White or night ground. Every fill (cards, tiles, pills, search, pressed rows) is
  panel (`Palette.bubbleAgent`: `#F6F6FA` / `#1E2129`). Text is ink, secondary is muted, footers tertiary. No accent
  on these pages. Colour comes only from content: service logos, agent faces, agent colour pairs. Danger only for
  error text, always with words.
- **Type:** system text styles so Dynamic Type works. `.title2` semibold appears only in the identity header.
  `.headline` for sections, `.body` medium for row titles, `.subheadline` for subtitles, pills and card names
  (semibold), `.caption` for status, `.footnote` for footers. Agent names keep Nunito where DESIGN.md says so (chat,
  Crew); on these pages they use the row title style.
- **Motion:** press = `Motion.press` (50 ms, scale 0.98). Hover and press fills = `Motion.hover` (120 ms). Revealed
  items ("Load more") = `Motion.fade` (120 ms). Pushing to a sub-page = `Motion.layout` (0.3 s spring, no bounce),
  with the new page moving in from the trailing edge plus a fade and the old one going to the leading edge. No
  entrance animations when a page loads.

### Where it meets v52 and the rules above
1. **Titles.** "No large titles" (Typography) and Kai's 23 Oct preference for compact bars still hold for the tabs
   (Crew, Feed, Work) and for chats. The identity header is allowed only on hub pages that are about one thing (You,
   an agent, a person, Extensions). It is content that scrolls away, and on the agent and person pages it replaces
   v52's centred hero.
2. **Search.** "No top search bars" still holds for the tabs: they search from the bottom dock ("Ask about your
   work…"). The capsule search is only for catalogue pages: Extensions, a project's topic list, Pages.
3. **Faces have no tile.** Agent faces sit straight on the row or card (Shapes: no tile behind bots), at 46 in rows
   and 56 on cards. The 64 pt panel tile is only for logos, skills and SF Symbols. The card's own fill is allowed.
4. **Feed is not this.** Feed posts stay social posts (who, when, a line or two, one attachment). No sections,
   carousels or pills there.
5. **Content order is v52's.** Your-turn items first, then by time. Topic and Work rules come from v52 and the
   2026-11-30 topic answer in decisions.md, not from this section.
6. **No steps.** Nothing on these pages shows tool steps or step counts (Kai, 2026-11-29).

### Which pages adopt it first
1. **Agent page** (v52 `a:`; being built on flow/ios-rebuild-agent-review).
   - Identity header: face 56, no tile; name; one line of what it does. Message / Call / Share as three pills under it.
   - Glance: three equal cards (this month's spend, people as faces, topics).
   - Sections: "Routines" (rows: clock tile, schedule · last run, status word on the right). "Connectors & skills"
     (the Extensions rows themselves, trailing "Add" or done mark, per agent).
   - Then "Advanced" as one row into a `CardForm` with Asks before, model, limits and keys. Pause / Hide / Delete as
     a `CardSection` at the end.
2. **You** (v52 `me`; fixes from the 28 Nov review still apply).
   - Identity header: the person's sky picture, the name (not "This iPhone"), and "This Mac · iPhone · web" as the
     context line, which opens Devices.
   - Summary row: "3 people on 5 agents" with stacked faces, opening Who can use what.
   - Glance: three equal cards (People, Usage with its sparkline, Asks).
   - The groups below (Usage, Routines, Keys, Extensions; This phone; Privacy, About) stay `CardSection`: they are
     settings.
3. **Work** (v52 `work`, `p:`; flow ios-work-page).
   - A compact bar with no identity header and no inline search.
   - One section per project, with the project name as the title and "N topics ›" on the right.
   - Topic rows in the row shape: the last agent's face at 46 (no tile), or the topic's thumbnail on a tile. Title.
     The line under it is the ask with a red dot, the last line, or "3 PRs · 2 merged · …". Time in `.caption`
     tertiary in the trailing slot.
   - Six rows per project, then a footer: "Not shown: N agent runs without you · N small chats".
   - Project page: capsule search on top, sections "Your turn" / "Last 3 days" / "Earlier · N", 12 rows then
     "Load more topics".
4. **Person page** (flow/ios-rebuild-person-memory).
   - Identity header: initial disc, name, and "Can work · since 4 Nov" as the context line.
   - "Agents" section: rows with face, display name, access word, and "Remembers 3 notes ›" in the subtitle (28 Nov
     review). Rows, not cards, because each one opens its memory.
   - Pause and Remove in one `CardSection` at the end.
5. **Crew:** stays a list tab (Layout → Crew). Take only the pressed-row fill and `PressScale`. If People and Groups
   become sections, use the section title style.
6. **Feed:** does not adopt it (conflict 4).
7. **Extensions itself:** iPhone gutter 44 → 20.

## Blocks
Added 2026-12-02 by designer, for `docs/plans/dynamic-ui.md` (Kai approved it 2026-12-02). Blocks are the parts a
project page is built from. A template picks the blocks for each section (up to 4), its flow and script fill the block's fields through
`kith page fill`, and Kith draws it natively (KithUI on iPhone, the React renderer on Mac and web). The agent supplies
values, never a look. Board: `docs/design/mocks/blocks.jpg` (each block in each place, the states, dark, AX3, the
fallback); source `~/Workspace/design/kith/dynamic-ui/gen.py`. The drawn project pages:
https://claude.ai/artifact/8ygyc1gfyMerqkMAcTktRU (`gen2.py`). Fields and closed lists live in
`serve/contract/blocks/contract.json`: on a field the contract wins, on a look this section wins.

### What a block is
- Data, never code: a `type`, an `id` (stable in its section; the same `id` again updates the block in place), the
  type's fields, and a required `fallback` (plain text, always written by the host from the fields; an agent's own fallback is replaced). `alt`
  is required on `image` and `chart`.
- The host adds `agent`, `topic`, `updated` and `answered`. An agent can't set them.
- Flat, one level: a section holds blocks, blocks never hold blocks. Items inside `rows`, `facts`, `choice` and `form`
  are fields, not blocks.
- **Tones**, where a block lists them: `neutral` (default), `good` (positive), `bad` (negative), `waiting` (the 7 pt
  ink dot). `good` and `bad` always come with a word or a sign (+, −, a check); colour is never the only signal.
- **Colour comes from roles:** ink, muted, line, panel, positive, negative, and on asks the author agent's pair, which
  the host applies. A block carries no colour, so dark mode is the same roles (Colors).

### The ten blocks
- **text** (words): `md` with paragraphs, bold, italic, inline code and one level of bullets (links go in a `link` block). No headings: the section
  has the title. `body` in Body; `note` in `.footnote`, muted. Past 600 characters it folds to its first lines +
  "more · N lines".
- **rows** (a short list: what's in a release, bookings, applications): 1-12 items of `lead`, `title`, `sub`?,
  `trail`?, `tone`?, `open`?.
  - On a page: no container, rows at least 46 pt, 9 vertical padding, no side padding (rows align with the section
    title), a hairline between rows and none above the first or below the last.
  - Lead kinds: `none`, `icon`, `face`, `logo`, `thumb`, `time`, `letter`. `face` is an agent's or a person's picture
    (no tile); `logo` is a service logo (`ServiceLogo`); `thumb` is a host file (radius 8); `icon` is a symbol from the
    closed list on a panel tile (radius 8, the symbol 15 medium, muted); `letter` is one character on the same tile
    (Inter 700, muted: a company with no logo); `time` is JetBrains Mono 12, muted, in a column sized to the longest
    time (min 52). Lead 28 pt, 12 from the text, top-aligned with the title.
  - Title `.subheadline` semibold, ink, one line. Sub `.footnote` muted, up to two lines. Trail `.caption` tertiary,
    on the right, top-aligned, in the tone's colour when it has one.
  - A row with `open` is a button with the pressed fill (Page style, Row).
  - Six rows show; then the section title's right side reads "12 ›" and opens the rest.
- **facts** (label and value pairs; the Info card): 1-8 items of `label`, `value`, `tone`?. The Info card's group as
  it ships (Reply cards, Info): a white (night) group, radius 12, a 1 pt line ring because it sits on white, rows at
  least 38 pt, padding 10 / 10, hairlines between rows. The label column fits the longest label (min 52, max 40% of the
  width), 12 gap. Label `.footnote` muted; value `.footnote` medium ink with tabular figures; a `good` or `bad` value
  in positive or negative (the value is already words). A pair with no label spans both columns.
- **metric** (one to three numbers): 1-3 items of `label`, `value`, `unit`?, `delta`?, `tone`?, `spark`? (at most 30
  points). Equal cells side by side, 8 apart, each a panel fill, radius 14, padding 10 / 11. Label `.caption` muted;
  value `.title3` semibold ink with monospaced digits; delta `.caption2` in the tone's colour with its sign
  ("+$17 today"); spark an 18 pt high, 2 pt ink line, no axes, no dots. Never a dashboard: three numbers is the most.
- **chart** (a trend or a comparison a number can't carry): `kind`, `series[]` (1-2 of `name`, `points[]`, whole
  numbers), `prefix`?, `suffix`?, `decimals`? (0-2), `alt`. An optional one-line heading above it in `.caption` muted
  ("Spend by agent · December").
  - `bars`: up to 7 horizontal bars, one per line, 7 apart: label column 72, the bar, value column 44 right-aligned.
    Bars 8 pt high, radius 4, ink on a panel track. Label and value `.footnote` (value medium, tabular).
  - `line`: up to 60 points, 160 pt high on a page. Series 1 ink 2 pt, series 2 muted 2 pt dashed. Axis labels
    `.caption2` tertiary; one baseline hairline, no grid.
  - No pie, stacked, area or dual axis.
- **image** (one picture or a video poster): `file` (a host file, never a URL), `alt`, `caption`?, `ratio` (`wide`
  16:9, `square` 1:1, `tall` 4:5), `video`? (its duration). The column's full width, radius 14, a panel fill while it
  loads. A video gets a 40 pt play disc in the centre (ink at 45%, white `play.fill`) and its duration bottom right
  (`.caption2` semibold white on ink at 50%, radius 6, 8 from the corner). Caption `.footnote` muted, 6 under it.
- **choice** (a question only the person can answer): `ask`?, `options[]` (2-4 of `{id, label, line?}`), `multi`?,
  `until`?.
  - It is the tinted decision card (Decision card; Reply cards' one colour rule): the author agent's pair at low
    strength, applied by the host, on the same surface as the shipped decision card.
  - Header: the agent's face (22) + the ask in `.subheadline` semibold, ink. An optional line under it in `.footnote`
    muted.
  - Options stacked, 6 apart, each at least 44 pt, radius 12, white (night) with a 1 pt border; label `.subheadline`
    medium. An option with a `line` shows it under the label in `.caption` muted.
  - **All options look the same.** No option is primary, ink or tinted, so an agent can't steer the answer by
    emphasis. A picked option gets a 1.5 pt ink border and semibold until the card folds.
  - Only in the `ask` place, at most one per container, and last.
- **form** (a few things at once): `fields[]` (1-6 of `label`, `kind` = text | number | date | time | toggle | pickOne,
  `value`?, `options`?) and `submit` (a verb). On the same tinted surface, the Reply cards Form layout: a white group,
  radius 12, rows at least 42 pt, label 52 `.footnote` muted, value `.subheadline` medium, chevron or up-down in faint.
  Then two buttons 10 under it, equal width, 40 high: `submit` primary (ink) and "Not now" secondary. Stock controls
  for editing. Never a password, key or secret field: those go only through the Key card.
- **progress** (how far an outcome has got): `done`, `total`, `label`. One line: the label in `.subheadline` semibold
  on the left, "14 of 16 merged" in JetBrains Mono `.caption` tertiary on the right. Under it, 6 apart, a 4 pt bar,
  radius 2, ink on a line track. It counts things done for the person; never tool steps, step lists or a percent of
  thinking.
- **link** (somewhere else in Kith or on the web): `to` (topic | project | page | agent | person | file | url), `ref` or
  `href`, `label`?.
  - A topic, project, agent or person is a chip: panel fill, radius 9, padding 5 / 9, a 13 pt symbol, `.caption`
    medium muted with the name in semibold ink ("from **Migrations run once**").
  - A page, file or url is a row: a 1 pt line ring, radius 12, padding 8 / 10, a 40 pt thumbnail (radius 8) or a `doc`
    tile, the title in `.subheadline` semibold, the domain in `.footnote` secondary ink (`#3A3D45`), and
    `arrow.up.right` (11, faint) on the right, never a boxed arrow.
  - The host resolves each target for the viewer and drops one she can't reach; nothing shows greyed out. `https` only.

Old cards map onto blocks: Info → `facts`, News → `rows`, Numbers → `metric` + `chart`, Options and Decision →
`choice`, Form → `form`, Result → `rows`, or `link` + `facts`. The Plan card is gone (no steps, 2026-11-29).

### Where blocks go
- **Glance** (Work): under a project's title, whose right side reads its kind + chevron ("Release ›", opening the
  project page). The template's `glance` place: up to 4 blocks, read-only; a `metric` there holds at most 2 items, and
  only `metric` or `progress` blocks go there. Then the project's topic rows. A project with no template keeps its
  topic rows only.
- **Page section** (a project page): Page style. Section title `.headline`, 12 to its content, sections 28 apart, no
  container, gutter 20 on iPhone. A section holds up to 4 blocks, 10 apart. Up to 20 blocks across the page. No
  `choice` or `form` in a section. The title's right side carries the source (the filling agent's face 16 + "as of
  9:12" in `.caption` tertiary) or a count + chevron.
- **Waiting on you** (the template's `ask` place, fixed, top of a project page): holds `choice` and `form` blocks, 8
  apart, ranked by the host. The Work list shows the same asks as Your turn rows, never as cards.
- **Later** (drawn on the board, not built): chat and room (text + up to 3 blocks, at most one `choice` or `form`,
  last; blocks sit under the bubble at the column's width, 9 apart) and Feed (one attachment: `image`, `metric`,
  `chart`, `rows` with 3 shown, `choice` or `link`; never `form`, `facts` or `progress`, so Feed stays posts). Feed topic posts may carry a small block stack (one-attachment rule bent for topic posts only): see docs/plans/proactive-feed.md.

### States
- **Loading:** a skeleton shaped like the block (Page style, Loading), only while the host fetches a file or a
  section's first data. An agent at work is never a block state.
- **Update:** a block resent with the same `id` replaces the old one, and changed values crossfade (`Motion.fade`,
  120 ms). No new message, no "updated" row.
- **Empty:** the section's `empty` sentence in `.footnote` muted ("No applications yet."), or the section is left out.
- **Fails checks, or a type this app doesn't know:** the block's `fallback`, drawn as `text` body, with no warning. An
  unknown block with options still shows them numbered, and a typed reply answers it.
- **Couldn't refresh:** the last good blocks stay, with one line under them in `.footnote` muted with
  `arrow.clockwise`: "Couldn't refresh · 2h ago". Tapping it retries (44 pt target).
- **Stale:** past the section's `fresh_for`, its right side reads "as of 9:40". Nothing is dimmed or greyed.
- **Answered:** `choice` and `form` fold to one pill (card-folded): a DoneMark, "You picked **Ship tonight**",
  the time. The answer goes into the topic as the person's own message.
- **Expired:** past `until`, or replaced by a newer block with the same `id`: the pill reads "No longer needed · 9:41",
  with no check.
- **Missing image:** a panel tile at the block's ratio, the `photo` symbol in faint, and the `alt` in `.caption` muted.
- **New section:** a "New" tag beside its title (`.caption2` semibold, white on ink, radius 6) until the person leaves
  the page.

### Accessibility
- Text styles everywhere, so Dynamic Type works. No fixed sizes in a renderer.
- At accessibility sizes (AX1 and up): `rows` move `trail` under the title, `facts` put the label above the value,
  `metric` cells stack one per line, and `chart` draws as `facts` (label, value).
- VoiceOver:
  - `rows`: one element per row ("title, sub, trail"); a row with `open` is a button.
  - `facts`: "label, value". `metric`: "label, value, delta", with the sparkline hidden.
  - `chart`: an `AXChartDescriptor` on iPhone, a table with the `alt` as its caption on desktop.
  - `image`: its `alt`; a video's play disc is a labelled button.
  - `choice`: each option is a button, and the fold is announced. `form`: stock controls.
  - `progress`: the value "14 of 16 merged". `link`: the link trait, with a label that names where it goes.
- Every target is at least 44 pt. With Reduce Motion the crossfade stays and nothing moves.

### What a block may not control
- **Look:** font, size, weight, colour (no hex, no tint: the host adds the author's pair to asks), padding, alignment,
  width, height, position, order inside a section, radius, animation, or which option stands out.
- **Content outside its fields:** icons off the closed list, emoji as icons, raw HTML, scripts, expressions or
  conditions, remote URLs (images come only as host files), and deep links outside `link`'s targets.
- **What the host owns:** the author (face, name), Waiting on you and Your turn and their rank, Feed order,
  notification loudness, badges and counts, the page frame, and section order (that is the person's).
- **Host-only cards.** Approval, Access, Key, Command and Draft stay host-built (Reply cards) and are never blocks:
  they carry a grant, a secret, a command on the Mac, or a send as you. No block may say Allow / Deny / Always allow,
  show a lock, shield or key, ask for a secret, or show a command to run. The icon list leaves those symbols out, and
  the host refuses a `choice` whose words copy a host card. The cards that change a page (Make template, Add to page)
  are host-drawn too.

### Renderer tokens
One metrics type per app holds the literal values below (iOS `BlockMetrics` in `KithUI/Blocks/`, desktop
`--kith-block-*` in `renderer/blocks/blocks.css`), so nothing is typed twice. Desktop sizes are the iOS defaults
times `var(--scale)`.

| Block | Type | Spacing, sizes | Radius | Colours (iOS `Palette.` / desktop `--kith-`) |
|---|---|---|---|---|
| Section frame | title `.headline`; source `.caption` | title → content 12; sections 28; blocks 10; source face 16; gutter 20 (44 at ≥ 700) | none | title `ink`; source `tertiary` / `muted` |
| text | Body; note `.footnote` | fold past 600 chars | none | `ink`; note `muted` |
| rows | title `.subheadline` semibold; sub `.footnote`; trail `.caption`; time lead mono 12; letter lead Inter 700 13 | min row height **46**; padding 9 v (`KithSpacing.rowV`), 0 h; lead 28, gap 12; time column min 52; 6 shown | lead tile and thumbnail 8; pressed fill 16 (Page style) | title `ink`; sub `muted`; trail `tertiary` / `muted`, or the tone; tile `panel`; hairline `line` |
| facts | label `.footnote`; value `.footnote` medium, tabular | row min 38; padding 10/10; label column 52 to 40%; gap 12 | 12 | group `background` / `ground` + 1 pt `line` ring; label `muted`; value `ink`, `positive` or `negative` |
| metric | label `.caption`; value `.title3` semibold, monospaced digits; delta `.caption2` | cells 8 apart; padding 10/11; spark 18 high, 2 pt | 14 (`card-report`) | cell `panel`; value `ink`; delta `positive` / `negative` / `tertiary`; spark `ink` |
| chart | heading `.caption`; labels and values `.footnote`; axis `.caption2` | bars: columns 72 / flex / 44, gap 8, 7 apart, bar 8 high; line: 160 high | bar 4 | bar `ink` on `panel`; series 2 `muted` dashed; baseline `line` |
| image | caption `.footnote`; duration `.caption2` semibold | play disc 40; duration inset 8; caption +6 | 14; duration 6 | placeholder `panel`; disc `ink` 45%; duration chip `ink` 50%, white text; missing: symbol `faint` / new `--kith-faint` |
| choice | ask `.subheadline` semibold; line `.footnote`; option `.subheadline` medium, its line `.caption` | surface padding 14; face 22; options 6 apart, min 44, 13 side padding | surface `KithRadius.card` 18; option 12 | surface: iOS `DecisionCard` tint (`AgentTint.resolve(agent)`, `tint.b.opacity(0.32)`), desktop `.kc-decision.asking` + `pairStyle(pairOf(...))`; option `background` / `ground` with 1 pt `border` / new `--kith-border` (#E7E8EE / #2C303A); picked 1.5 pt `ink` |
| form | label `.footnote`; value `.subheadline` medium; buttons `.subheadline` semibold | rows min 42; label 52; buttons 40 high, 10 below the group, 8 apart | group 12; buttons 12 (`button-primary`) | same surface as choice; group `background`; chevron `faint`; submit `ink` with `background` text; Not now `background` + `border` |
| progress | label `.subheadline` semibold; count mono `.caption` | bar 4 high, 6 under the label | 2 | bar `ink` on `line`; count `tertiary` / `muted` |
| link (chip) | `.caption` medium; name semibold | padding 5/9; symbol 13 | 9 | `panel`; text `muted`; name `ink` |
| link (row) | title `.subheadline` semibold; domain `.footnote` | padding 8/10; thumbnail 40; arrow 11 | ring 12; thumbnail 8 | 1 pt `line` ring; domain `ink2` / new `--kith-ink2` (#3A3D45 / #D5D9E0); arrow `faint` |
| Folded pill | `.footnote`; bold part semibold | padding 6/11 (`card-folded`) | `KithRadius.chip` | `panel`; DoneMark `muted`; text `muted`, bold part `ink` |
| Couldn't refresh, empty, "as of" | `.footnote` / `.caption` | 44 pt tap target on retry | none | `muted` / `tertiary`; never dimmed |
| New tag | `.caption2` semibold | padding 2/6 | 6 | `background` text on `ink` |
| Motion | | update crossfade `Motion.fade` 120 ms; fold `Motion.layout`; press `Motion.press` + `PressScale`; skeleton pulse 0.9 s via `phaseAnimator` / `TimelineView`, never `.repeatForever` | | |

## Do's and Don'ts
### Do:
- Keep the bottom to the chat box (+ attach, field, mic).
- Keep rooms flat chats; show handed-off work as one card that updates in place, fold what's done.
- Let the crew bring the colour; keep chrome white and glass.
- Show machines only when something needs attention or the user asks.
- Reuse stock iOS controls before drawing anything custom; a new style becomes a component first.
### Don't:
- Large or display titles, top search bars, bottom tab bars, a call button that stays visible while typing. (The two
  exceptions, a hub page's identity header and a catalogue page's search, are in Page style.)
- Tiles or frames behind bots; recolouring the eyes or the cube logo.
- Grain, strong gradients, or the logo gradient as a page background.
- Floating bots or decorative motion on home.
- Emoji or Unicode glyphs as icons.
- Secrets in a chat, a card the agent can read, or a text twin; keys go only through the Key card's secure field.
- Blocks an agent styles itself (an agent fills a block's fields; Kith picks every look), a block that copies a
  host-only card (Allow / Deny, a lock or key, a secret field, a command to run), or more than one host card per reply.
- A topic per message, or topics inside topics.
- An always-on context ring or percent on lists, top bars or Board.

## Open
- Reply cards need backend. The host builds every reply card and every host-only card. Blocks are the one thing runs
  send, as data through `kith page fill` into a template's slots (Blocks; settled with Kai 2026-12-02); chat, room and
  Feed blocks wait for the Later phase of `docs/plans/dynamic-ui.md`.
  Report cards: code projectors for known tools (routines, message_bot, plan, send_file), then Jev (pick-only model:
  it picks the type and which strings fill each slot, never writes a word) sorting other tool results and finished
  replies into report cards, behind one owner opt-in. Asking cards (Options, Form, Approval, Access, Key, Command)
  come only from structured sources: a permission request, MCP elicitation, AskUserQuestion or the host itself, never
  from Jev. Still needed: a host endpoint for an owner-only terminal with a command typed and not run (today only
  setup steps stream a terminal), and app calls for grant / set / revoke. Apps draw cards natively (SwiftUI on iPhone,
  React on desktop); an unknown type shows the plain tool row. (architect, settled with Kai 2026-10-25)
- Rooms, slices 1-2 (architect's purpose-rooms plan, 2026-10-25): before the build, fix the bugs underneath (the owner
  can't answer cards on his own `kith ask` runs; a fresh terminal takes no writer claim), model-check the handoff
  states, then one coder brief. Later, after Kai tries these (drawn on `rooms.png`, not decided): the peek sheet, the
  room list with labels and New room, the home Goes-to card and "Who should take this?", the Left off strip, a
  routine as a room, Jev cards in rooms.
- News cards need the host to post a routine's `kith-send` into the app chat (today Telegram only).
- Context needs the host to expose per-request tokens and the agent's compaction point to the apps, and a Compact now
  call.
- Bot-to-bot conversation view: unchanged until group and team modes (threads3) settle.
- Home router ("Goes to"), "Search the crew's memory" and Correct need backend first; the box filtering the list in
  place does not and ships with Chat home.
- Session context (what an agent loaded and wrote for a session): context.png chip and context2.png agent-sheet card both rejected by Kai (2026-10-23); new direction needed. Places are named by project (briefcase icon), folder only outside a project.
- Any room member may join a session someone else started (Kai, 2026-10-23); the backend still refuses non-owners.
- Branding: confirm the preset palette for user colours (gradient + plain versions of the 15 pairs).
