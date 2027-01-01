# Guest's own connectors: a shared agent using an invited person's own account

Status: **accepted** (Kai, 2026-12-08: defaults). Proposed by architect, 2026-12-08, read at origin/main e50640f19. Model:
`GuestAccounts.tla` passes, and its six broken variants fail (results in section 9). Kai's answers to the six decisions
are in section 8.

**P1 to P4 are built** (2026-12-08: core #1802, launch #1805, host #1835, web and Mac #1868, iPhone #1869, remove and leave
#1867), for one app: Google Drive, read-only (`read_only_scopes` in `serve/host/src/market/composio/guest.rs`). P5 is not
built. Section 1 is how it was before.

Model and TLC results: section 9. The model files are in verification/guest-accounts/.

Goal: when Kai shares agent X with Ben, X can use **Ben's own** Google Drive (later any connector) in **Ben's runs
only**. Kai's accounts never reach Ben's runs, Ben's account never reaches Kai's runs or anyone else's, and Ben can take
his account back without Kai.

## 1. Today

- A guest run gets `kithpermit` only, and only on Claude. `launch/mcp.rs:43` returns the permit server alone for a
  non-owner. `plan.rs:1303` calls `mcp_config` only when `p_owner`. Bash `merged_mcp` drops everything for a guest
  (`kernel/bin/kith:1468`). See docs/plans/connectors-engine-mcp.md section 3.
- Parts of a person's account already exist below the launch:
  - `granted` (`core/kernel/src/secrets/grants.rs:64`) reads `grants[agent@person]` first.
  - It refuses a profile whose `person` is someone else.
  - The host's per-call check `market/access.rs:95 decide` reads only `agent@person` for a guest, never the agent's own
    row, and refuses a cut-off person.
- Three gaps stop this from simply being switched on:
  1. **Fallback.** `granted` falls back to the agent's own row when no `agent@person` row exists (`grants.rs:80`). A
     connector is not `personal`, so `owner_of` lets Kai's profile through. For a key-injected stdio connector (plan
     section 7.3, option B) nothing asks the host, so a guest's server would start with Kai's key. TLC:
     `brk-fallback-keystdio` breaks G1 in 3 steps.
  2. **One Composio account per computer.** `composio.rs` has one `user_id` per computer. `account()`
     (`composio.rs:608`) picks the toolkit's one connection, and `composioCall` (`api/marketplace.rs:88`) ignores the
     `Held` profile the check returns.
  3. **Remove keeps their profiles.** Removing a person keeps the profiles they own (`authority/revoke.rs:691`). That
     is wrong for tokens a guest connected themselves. TLC: `brk-keeptokens` breaks G4.
- There is no Google Drive connector in the repo. In Kith today, Drive means the Composio `googledrive` toolkit.

## 2. Shape

```mermaid
sequenceDiagram
  participant B as Ben's app (iOS or web)
  participant H as Kai's host
  participant C as Composio
  participant K as Core (authority)
  Note over K: Kai's share of X with Ben has own_accounts on
  B->>H: myAccountConnect googledrive
  H->>H: pending sign-in bound to Ben and his start epoch
  H->>C: connected_accounts link for Ben's user id
  H-->>B: sign-in URL
  B->>C: Google consent in Ben's browser
  H->>C: status poll sees active
  H->>K: profile composio-googledrive/g-xxxx, person Ben, by_person
  B->>H: myAccountUse X googledrive
  H->>K: one tx checks the share switch, Ben live, profile Ben's, then writes grants X@Ben
  Note over H,K: Ben's run of X starts the server with X@Ben only, the host checks each call
```

## 3. Sign-in and where the tokens live

| | A. Composio, one user per person (**recommended v1**) | B. Kith OAuth, tokens in Kai's core envelope | C. Ben's own computer |
|---|---|---|---|
| Works for Drive now | yes (toolkit exists, Composio owns the callback, any browser) | no Drive MCP server in the catalog; Google gives out no dynamic client, so Kith would need its own verified Google app | needs Ben to run Kith plus a Mac link |
| Where the Google token is | Composio, under a `user_id` Kai's host makes for Ben | Kai's Mac, vault slot `oauth:<id>/<acct>@<inc>` (`oauth.rs`) | Ben's Mac |
| Who can use it outside Ben's runs | anyone holding Kai's Composio key (Kai's Mac) | Kai, as admin of his Mac | no one on Kai's side |
| Sign-in from the web invite surface | yes (a plain URL) | needs the cloud bounce to hand `code` + `state` to the host (the PKCE verifier stays on the host, so this is safe) | n/a |

- **A** keeps Ben's account apart from Kai's by Composio user id. Kai's own listing already keeps only the computer's
  user id (`composio.rs:259`), so Ben's accounts never show up in Kai's own picks.
- Per person, the host stores `{person (first id), start epoch, composio user_id (random), connected_account_id}`
  beside the profile. A fresh start (re-add) gets a new user id.
- B is phase 5, for remote MCP connectors that support dynamic client registration. C is parked: it is the only
  option that leaves Kai no standing access.

**Kai's privacy exposure (say it plainly in the UI).**
- Whatever Ben's runs fetch from Drive lands in transcripts and in X's files on Kai's Mac (`files/people/<id>`, the
  session logs). That is true whichever option holds the token.
- With A or B, Kai can in practice read all of Ben's Drive at any time: Kai owns the Composio key and the Mac.
- What Kith enforces is that **Kai's agents** never use it outside Ben's runs. It cannot stop Kai himself.
- The real levers are scope and revocation:
  - ask for read-only scope where the auth config allows it (check Composio's and Google's current docs before
    building);
  - show Ben where to revoke (his Google account's third-party access page);
  - have Disconnect in Ben's own app.

## 4. The grant

- **The owner's switch.** A new field on Kai's share row, `members[X][Ben].own_accounts` (core.db authority). It is
  off by default, and Kai turns it on in the share sheet. Because it sits on the membership row, it follows that row's
  rules: revoke leaves it as it is, undo restores it, unsharing drops it.
- **Ben's act.** `myAccountUse(agent X, connector)` writes `grants[X@Ben][<id>] = <id>/g-xxxx`.
  - It is one core transaction that re-reads `own_accounts`, Ben not cut off, X shared with Ben, and the profile's
    `person` == Ben.
  - It reuses the rev-CAS and "person not revoked in the same transaction" rule (AccountGrants fix `rev`).
  - TLC: `brk-split` (switch read, then a later write) breaks G5.
- **The rows stay owner-allowed, not owner-made.** That is the one change to I2. The rule becomes: an `agent@person`
  row exists only while the owner's switch for that share is on.
- Turning the switch off, or unsharing X from Ben, deletes the `X@Ben` connector rows **in the same transaction**.

## 5. The launch (what changes in I2 and where)

New I2: "a guest run starts only connectors in `grants[agent@person]` whose profile is that person's own, never the
agent's own row, never a package `mcp.json`, and never in a room, helper or bot run".

| Place | Change |
|---|---|
| `core/kernel/src/secrets/mcp.rs` `wanted` (:51) | For a non-owner: the services of `grants[agent@person]` (connect-granted), plus `needs:` only when that row holds them |
| `core/kernel/src/secrets/grants.rs` `granted` (:64-80) | A run for a non-owner never falls back to the agent's own row for an MCP server. The profile must be `person` == the run's person (canonical id). This is a MUST: the only fence for key-stdio connectors |
| `core/kernel/src/launch/mcp.rs` `merged` (:43) | Non-owner: `kithpermit` plus the person's granted servers. The package's `mcp.json` stays owner-only |
| `core/kernel/src/launch/plan.rs` (:1303) | Call `mcp_config` for a guest too, with `sctx.person`, Claude only. Skip it for room runs (`KITH_ROOM_MEMBERS`), nested and helper runs, and bot guests |
| `kernel/bin/kith` `merged_mcp` (:1468) | Leave as is: it drops connectors for guests, which fails closed. Note the parity difference in the difftest corpus until bash retires |
| `serve/host/src/market/access.rs` `decide` (:95) | Also refuse a profile whose `person` is not `who.person` (owner runs included). Today the host has no ownership check |
| `serve/host/src/market/composio.rs` + `composioCall` | Use `Held.profile`: a guest profile maps to its own `user_id` + `connected_account_id`. Never fall back to "the toolkit's one account" |

- Identity stays as it is today: the server's env carries `KITH_PERSON`, written by the launch. Its MCP children run
  outside the guest's Bash sandbox, and the sandbox denies the guest's Bash the host token.
- Later (SHOULD): have the guest's proxies present the run token, and let the host take person and agent from the
  core's `run.resolve`, so a missing env var can never read as "owner".
- Engines: Claude only. Guests are refused on any other engine (`serves_guests`). The host chat's Claude branch already
  carries `mcpServers` in `_meta.claudeCode.options`.

## 6. Revoke, undo, remove, leave, disconnect

| Event | Grants | Ben's tokens | Live session |
|---|---|---|---|
| Revoke (suspend) | untouched | untouched | the next call is refused (`decide` reads `cut_off`); the run ends with its token |
| Undo | restored as the rows are (nothing was cut) | untouched | — |
| Switch off / unshare X | `X@Ben` rows deleted, same transaction | kept (Ben's; other agents may use them) | the next call is refused (G3) |
| Remove, or Ben's leave | deleted in the remove transaction (`forget`) | **deleted**: closing mark, then the vault slot / Composio connected account, then the provider revoke, retried until done (level-triggered, as `removal::settle_owed`) | ended |
| Ben's Disconnect (his app, no Kai needed) | his rows for that profile deleted | deleted as above | the next call is refused |
| A late OAuth or Composio finish | — | lands only if Ben is live and in the start the sign-in began in (epoch fence; `brk-nofence` breaks G4) | — |

Undo after a leave restores nothing: the tokens are gone, and the grant rows carry no stamp any undo matches (Leave
design L-B).

## 7. Must stay true, phases, checks

Invariants (TLC names in brackets):
- **G1** A guest's run uses only that guest's own account. [OwnOnly]
- **G2** No call after revoke, remove or leave. [NoCallAfterCut]
- **G3** Every call is covered by the row as it is now. [CallGranted]
- **G4** A removed or departed person has no account on the host, and no late finish makes one. [NoAccountWhenGone]
- **G5** A row exists only while the switch is on and the profile is the person's live one. [GrantNeedsAllow]
- **G6** (not modelled) An owner run never uses a person-owned profile. Same for rooms, helpers and bots.
- **G7** (not modelled) A rename moves the profile's `person` and the `agent@person` key together (revoke.rs:500 does
  both today: keep it so).

Phases:
- **P1 core/kernel**: the `wanted`/`granted`/`merged`/`plan.rs` rows above, `own_accounts` on the share row, and
  unshare deleting the rows.
- **P2 host**: per-person Composio user ids, profile ↔ connected account, `decide` ownership.
  - New member methods: `myAccounts`, `myAccountConnect`, `myAccountUse`, `myAccountDisconnect`.
  - They break I1 on purpose and must be justified on the member list. They take no agent or person argument beyond
    "an agent shared with me".
- **P3 apps**: Ben's account list and connect sheet (iOS and web), the switch in Kai's share sheet. Designer first.
- **P4 remove/leave**: delete self-connected profiles and their provider accounts.
- **P5 (later)**: Kith OAuth for remote MCP connectors via the cloud bounce. Option C stays parked.

Checks to extend (how is coder's):
- **invitee access** (`roles_props.rs`, `botguests_props.rs`): the four member methods. A member cannot name another person's profile, an unshared agent, or
  a room.
- **revoke-access**: a call after suspend is refused, undo restores, and remove/leave delete the rows and tokens;
  `run.sh` stays green.
- **run tokens** (`runauth_props.rs`): unchanged unless the SHOULD above lands.
- **AccountGrants.tla**: fold `GuestAccounts.tla`'s G1-G5 in, or keep it beside. Add renames before P2 merges.
- The difftest goldens `secrets-connector-mcp-config-person-*`: add a guest launch row.

Risks: Composio sees Ben's data, and Kai pays for Composio. The Google consent screen names Composio, not Kith or
Kai. Drive's broad scopes are Google "restricted" scopes, which is why there is no Kith Google app in B. Ben's content
lives in X's per-person memory on Kai's Mac.

## 8. Decisions for Kai

Kai answered all six with "defaults" on 2026-12-08: the recommended option in each. The rejected options stay listed,
marked not chosen.

1. Where Ben's token lives: **A, Composio per person**. settles 2026-12-08 (Kai: defaults). Not chosen: B, Kith's own
   OAuth on the Mac; C, Ben's own computer (later).
2. How Kai approves: **one `own_accounts` switch per share**. settles 2026-12-08 (Kai: defaults). Not chosen: a card
   each time Ben connects; no approval.
3. Scope: **read-only Drive by default** where the toolkit allows it. settles 2026-12-08 (Kai: defaults). Not chosen:
   full scope.
4. On remove or leave: **delete Ben's tokens and revoke at the provider**. settles 2026-12-08 (Kai: defaults). Not
   chosen: keep them as profiles are kept today.
5. Rooms and Ben's bots: **never use Ben's accounts**. settles 2026-12-08 (Kai: defaults). Not chosen: allow a room
   whose only other member is Kai.
6. Cost: Ben's Composio calls go on Kai's Composio account, like his runs ("Kai pays"): **no extra cap**. settles
   2026-12-08 (Kai: defaults). Not chosen: a per-person monthly cap.

## 9. Model results (GuestAccounts.tla)

Architect, 2026-12-08, tools/tlc.sh. Model of one owner, one shared agent and guests: a guest's own account (connect,
finish, use, disconnect), the owner's per-share switch, suspend/undo, remove/leave, re-add, runs that start with one
account and a host check per call.

| cfg | flags off | verdict |
|---|---|---|
| design (P = p1, p2) | none | PASS 263,100 states, depth 30, 10 s |
| design1 (P = p1) | none | PASS 1,280 states, depth 23 |
| brk-nofence | FinishFence | FAIL G4, 4 steps: sign-in starts, remove, the late OAuth finish makes an account for a removed person |
| brk-split | AllowInTx | FAIL G5, 7 steps: the guest's grant request reads the switch on, the owner turns it off, the write lands |
| fallback-hostfence | NoFallback | PASS 2,184: the host's per-call check alone stops a guest run started on the owner's account |
| brk-fallback-keystdio | NoFallback, PerCall | FAIL G1, 3 steps: a key-injected stdio server (no host call) runs for the guest on Kai's account |
| brk-nopercall | PerCall | FAIL G3, 8 steps: run starts, owner switches off (grant gone), the running server keeps calling |
| brk-keeptokens | GoneDeletes | FAIL G4, 4 steps: remove keeps the person's own profile (today's "profiles they own are kept") |

Properties: G1 OwnOnly, G2 NoCallAfterCut, G3 CallGranted, G4 NoAccountWhenGone, G5 GrantNeedsAllow.

Reading: NoFallback is the only fence for connectors whose secrets exec injects (option B key stdio); the host check
covers only host-made calls (sign-in, Composio). Both are MUSTs.

Not modelled: renames (R-rename aliases), rooms, bots, the Leave/undo stamp rules (Leave design L-B covers those rows).
