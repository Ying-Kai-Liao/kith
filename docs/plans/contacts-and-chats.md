# Plan: contacts and chats

Status: **reviewed by architect 2026-12-28.** PR 1 is in progress, the rest is not started. The product choices at the
end are open: Kai has not agreed to them. Written from the code at `50cbae0b7`; nothing here was tried on a device.

## Kai's words

"Do you think we should eb clear about the entity room? or contact? like it should base on common chat app, add friends
and so on, but with a feature to share agents, ro work with agent together, thats it"

## The model

| | What it is | Rule |
|---|---|---|
| **Contact** | A person, tied to their account | One per pair of accounts. Who added whom changes nothing you can do. |
| **Agent** | Yours, or shared with you | One owner. Sharing it is a grant to a contact. |
| **Chat** | Where messages happen | Any mix of people and agents. A room is a chat with more than two members. |

A contact grants nothing (rule C0 today, unchanged). Pin, mute, unread and order belong to the chat.

**The @ rule.** An @ means *my* agent. It runs once, on the one Mac of mine that holds it, and the reply is labelled with
its owner. The other person's agent is used in its own shared chat, never by an @ from me.

## What already matches

- One contact per pair (`contacts` is `UNIQUE (user_lo, user_hi)`, migration 0010). Adding by code or link gives no access
  (`routes/codes.ts`), and either side can end it. Mute is per account and per chat (`contact_mutes`, migration 0019).
- Who added whom no longer gates anything (#2130, #2131, #2132): sharing and bringing in agents check that you own agents
  and the contact is live and not paused (`takesAgents`), and people match by account id (`PersonChatMatch`).
- The host and the cloud take a share from either side (`serve/host/src/api/share.rs`, `acceptInvite` in `routes/invites.ts`).
- Only the sender's own Mac runs an @, and it matches only its owner's agents (`after_send`, `agents_here` in
  `serve/host/src/api/person_agents.rs`), so two people's agents with the same name never collide.

## What does not

1. **An @ can be sent and never answered, with nothing said.** `active()` in `person_agents.rs` needs the other person to
   hold a membership on *this* Mac. An invite makes one only on the inviter's Mac and a code makes none, so the @ is silent
   for the person who was invited, and for both sides of a code contact until a shared agent is opened.
2. **The @ can go to the wrong Mac.** With two Macs the phone takes the first that lists the contact, and every Mac lists
   every contact (`bindComputer` in `PersonChatScreen.swift`). The web app sends straight to the cloud, so an @ there never
   runs.
3. **"The first contact who added me" stands in for "the owner of this Mac"** in `HomeTopBar`, `BotListView`, `YouView` and
   `YouSharerPage`. With two such contacts the name can be wrong, and a Work row can open the wrong person's chat.
4. **Pins live in two places.** An agent's or room's pin is on the host and syncs. A person chat's is in one phone's storage.
5. **The home list is two lists.** Unmatched chats are drawn above everything. PR 1 fixes this.

## Changes, in order

**PR 1, iOS, in progress.** One home list, sorted by last message. An unpinned chat leaves the top. The inviter's chat is
pinned by default only for an account with no computer.

**PR 2a, iOS: ask who owns the Mac.** One lookup, used in the four files of item 3: the contact whose `directory.computers`
has that `computerId` under `other.userId`. The cloud already sends it. No match: no name is guessed and no chat opens. Also,
"Let her use it on her own" does nothing when the Mac has no person record (`agentAccess` in `PersonChatScreen.swift`): send
it through the share path (`shareAgent`). Tests: two contacts who both added me; the contact I added owns the Mac; no match.

**PR 2b, host then iOS: an @ runs, or says why not.** Needs choice 1.
- Host (`person_agents.rs`, `person_chats.rs`): if choice 1 is yes, `active()` becomes "contact live, and this owner has not
  paused or removed the account", read from the cloud's list *and* local state, since the list lags a local pause. `reconcile`
  and `post_reply` share `active()`; `other_name` needs a fallback. If no, the gate stays.
- Contract: `PersonChatSent` gains optional `notStarted: [{agent, reason}]`, reason `paused` or `notShared`, decided before
  the run is spawned. An old app ignores it; an old host omits it. Either can ship first.
- iOS: the @ picker lists the agents of all my Macs, and the message goes through the Mac that holds the first one named. An
  agent that did not start gets a line in the chat, also when it lives on another Mac. Web: say an @ needs the phone app.
- Tests, for each side of an invite contact and of a code contact with no membership: the run starts, or `notStarted` says
  why. Paused, ended, or paused mid-run: nothing is posted. Two Macs: one run. Adding a contact makes no membership or grant.
- Model first: `verification/revoke` lists these runs as a known gap. If the gate changes, the architect models it before
  code.

**PR 3, cloud then apps: pins that follow the account.**
- Migration 0020 (or the next free number): `contact_pins(contact_id, user_id, pinned INTEGER NOT NULL, updated_at, PRIMARY
  KEY (contact_id, user_id))`. Unlike a mute, the row stores the choice: "unpinned" is not "never chose".
- `POST v1/contacts/{contactId}/pin {pinned, ifUnset?}` returns `Contact`; it writes only the caller's row, 404 if not on the
  contact. `Contact` gains optional `pinned` (absent: no choice, so the default holds) and `createdAt` (for choice 4).
- Cloud: `serve/contract/cloud/contract.json` and its generated files, `index.ts`, `routes/contacts.ts`, and the account
  deletion in `routes/webhooks.ts`. iOS: `CloudClient+Contacts`, `PersonChatStore`, `PersonChatLogic`, `InviteeCrew`,
  `BotListView`. Web: `sortRows`. The Mac app shows no person chats.
- Carry-over: a phone sends its saved pins and unpins with `ifUnset`, so a late phone can't undo a newer choice, and drops
  each only after success. Agent and room pins stay on the host. Pinned chats sit above pinned rooms, as PR 1 draws them.
- Deploy the migration, then the cloud, then the apps. On an older cloud the call is a 404: the app keeps the pin locally.
- Tests: the four mute tests in `contacts.test.ts`, explicit unpin against no choice, `ifUnset` losing to an existing choice.
- `contacts.ts` is in `verification/leave/drift.sh`: the PR says "model unchanged: leave" and why.

**PR 4, words.** Add friend, New chat, Share agent. The designer draws these screens first.

## Not doing

- Moving person chats and agent chats, or their pins, into one store. Person chats are sealed end to end through the cloud
  and work with no Mac on; rooms live on the owner's Mac. The app shows one kind of chat over both.
- Merging two accounts of the same human. Two accounts are two contacts.
- Any change to what a grant allows. Access stays default-deny.

## Open: only Kai can choose

1. open: may my agent answer in a chat with a friend I have shared nothing with? Default: yes, only when I @ it, starting at
   Ask level; the friend gets no access. If no: the app says "Share it first".
2. open: keep the inviter's chat pinned for someone with no computer? Default: yes, until they unpin it.
3. open: should someone who added you by code still not see your email? Default: yes, it stays hidden.
4. open: show a new friend's chat on home before the first message? Default: yes, sorted by when they were added.
