---
name: invitee-access
description: Property tests that an invited person, a room person and a bot guest never get more than they were granted - methods, chats, events, cards, folders, bots, helpers, access requests, and kith-auth's access rules on the file and on a stepped core. Tests are serve/host/src/api/roles_props.rs, serve/host/src/api/botguests_props.rs and kernel/tests/kith-auth-props.py.
---

# Invitee access never exceeds the grant

The costliest bug in Kith is an invited person or a bot guest reaching an agent, chat, folder, project, event, secret
or permission prompt they were not granted. The property tests run the real `roles` and bot-guest code on generated
inputs against a real store; kith-auth is checked with hypothesis on generated command sequences.

## Rules and the tests that enforce them

Generated (property tests):
- `serve/host/src/api/roles_props.rs`: `guard` lets a proven person through only for `MEMBER_METHODS` on their own
  live, granted chat, asked live every call; an unproven device only `proveInvite`; `respondPermission` only for a
  permission card of that chat, never a tool that `runs_code`, never a key or account card; `send` takes no folder
  or clear and only shared projects; `event_for` sends a person only their own chats' events; shaped answers carry
  no folder, cwd, command, path or error text; kith-auth and core answers fail closed (garbage, no answer or the
  owner is never a yes). Also run on a switched host, where kith-auth must never be run.
- `serve/host/src/api/roles_props/rooms.rs`: a room person sees a line only with an open stay, a live grant, and the
  line's gen at or after their join; a post lands only in the stay the live check found (`Hub::commit_room_post`).
- `serve/host/src/api/botguests_props.rs`: a bot is served only while its owner holds the agent now; bots reach only
  `BOT_METHODS` (pending bots `BOT_PENDING_METHODS`); a revoke or removal cuts at the next call; people manage only
  their own bots and give only agents they hold; `event_for_bot` sends only the bot's own conversations and rooms;
  at most ten live bots per owner; no cross-bot reads. Run on the file, a switched host and a stepped host.
- `serve/host/src/api/room_secrets_props.rs`: a room secret reaches only its live recipient bot, once.
- `room_points_props` (host api): a bot is served nothing from before it joined.
- `authority_props`, `guard_props` (host api): the core's answers equal kith-auth's
  and are never more permissive.
- `kernel/tests/kith-auth-props.py`: a person is allowed only by their own row or `*`; a bot only by its own row and
  while its owner is allowed now, never past its owner's access, jobs or helpers; removal removes bots and
  memberships; a new id starts with nothing (`forget`) and a retired id is never reused; no free-shell mode without
  `--trusted`; membership env refuses `PATH`, `KITH_HOME`, `DYLD_*`; a once never lets a revoked person in; a stepped
  home answers byte for byte as the file.

Examples only (no generated test):
- Paired computers reach only `PEER_METHODS`: `serve/host/src/api/peers_tests.rs`.
- Guest helpers never run wider than the caller's membership, nor while held: `kernel/tests/kith-guest-helper-check`.
- Access requests approved once, only for known, not cut-off people: `core/runtime/src/authority/tests/requests.rs`,
  `serve/host/src/api/access_core_tests.rs`, and the parity script in `serve/host/src/remote/cloud.rs`.
- Member reads (`memberFeed`, `agentCard`, `myUsage`): `serve/host/src/api/member_reads_tests.rs`.
- Renamed people, invite rooms, room-turn card withdrawal, `send.from`, `proposeRoomInvite`: the matching
  `serve/host/src/api/room_*_tests.rs` and `invite_rooms_tests.rs`; the rename order is model-checked in
  `verification/rooms/RoomsRename.tla`.
- Card bounds (a bot's owner answers its run cards only inside the bot's folders; no escape card):
  `serve/host/src/cards/tests.rs`.
- Bot rate and concurrency limits, the waiting queue, silence, proof window and tries: `bot_guests_tests.rs`.

## Code rules the tests rely on

- A new router method stays off `MEMBER_METHODS` and every bot list unless justified. The lists are in
  `serve/host/crates/wire/src/rpc.rs`, generated from `serve/contract/host/contract.json`. If a member method names a
  chat by a new field, teach the generator in `roles_props.rs` that field, or property 1 passes by never trying it.
- `member_call` runs `guard` before `route`. Nothing tests this order; it is checked only by reading.
- `send.from` is the owner's alone; `asRoomPerson` is stripped from every client body.
- A new event type, shaped answer or guest role needs a generator, a property, and a break shown failing. To show a
  break, use a per-thread switch on a scratch branch, never a process-wide env var (tests run in parallel).
- A failure is a bug unless the scenario cannot happen in the product; then fix the generator, never weaken the
  property.

## Open finding

- Bot-chat cards always go to the Mac owner: a bot guest's ACP cards are stored with approver `owner`, so the bot's
  invitee owner never answers them, against the bot-guests design. Accepted because it fails closed.

## Not covered

- The stand-in kith-auth prints one JSON object; the host ignores its exit status, so a failing process that printed
  `allowed: true` is not modelled. Person rows and kith-auth answers are generated independently.
- A rollback in the middle of a sequence, and `resolve`'s fallback to kith-auth when the core says not switched.
- Renames are never generated; `held_under`'s fallback when the core cannot answer is not run.
- Room secrets, access-request parity and peers were not re-run on a switched host.
- Handler payloads behind allowed methods (`upload`, `readUpload`, `react`) beyond shaping; nested secrets in an
  entry payload.
- The OS guest sandbox (`kernel/tests/kith-guest-sandbox-check`), cloud invite token hashing, helper MCP tools
  (`kernel/tests/kith-helper-mcp-check`).
- Bounds: two people, two agents, a few chats and entries, up to 8 bot operations (10 cases, for CI's time limit).
