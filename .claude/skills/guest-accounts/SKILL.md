---
name: guest-accounts
description: Model-checks (TLA+/TLC) that a shared agent uses an invited person's OWN connector account only in that person's runs and only while the owner's switch and the person's access allow it, never the owner's account in a guest's run, and that removing or leaving deletes the person's own accounts. Use when a change touches core/kernel/src/secrets/grants.rs `granted` (the agent@person row, no fallback for a guest), core/kernel/src/secrets/mcp.rs `wanted`, core/kernel/src/launch/mcp.rs `merged`, the guest branch in core/kernel/src/launch/plan.rs mcp_config, serve/host/src/market/access.rs `decide`, serve/host/src/market/composio.rs (the per-person user ids, composioCall's use of the held profile), the own_accounts switch on the share row and the myAccount* member methods, or remove/leave deleting a guest's own profiles (core/runtime/src/authority/revoke.rs), or the grant write that checks and cuts them (core/runtime/src/authority/secret_writes.rs `secret_grant`, including its `add` form; core/runtime/src/authority/own_accounts.rs `check_owner_grant`, `owner_cut`). Also use to answer "can a shared agent use a guest's own account outside that guest's runs, or the owner's account in a guest's run?".
---

# Guest accounts: a guest's own connector account, used only for that guest

Design: `docs/plans/guest-own-connectors.md` (accepted 2026-12-08). One owner, one shared agent, guests. A guest may connect
an account of their own (a person-owned profile whose tokens the host holds, or a Composio connected account under a
per-person user id); the owner has a per-share switch (`own_accounts`) that lets the agent use those accounts, and only for
that guest. `verification/guest-accounts/GuestAccounts.tla` models connect (sign-in start, OAuth finish), the switch,
suspend/undo, remove/leave, re-add, renames (rows keyed by person id, `was` ids, `canonical()`), and runs that start with one account plus the host's check on each call. `AccountGrants.tla` (the connectors design, 2026-11-30) rides along for the `ownonly_*` rows.

## Run it

```
verification/guest-accounts/run.sh                 # all rows of checks.tsv (about 12 minutes: design-ren2 and the ownonly_* rows are slow)
verification/guest-accounts/run.sh --show CFG      # TLC's full output (the counterexample) for one row
verification/guest-accounts/drift.sh               # which covered files changed since the sync commit
```

CI runs `run.sh` (job `guest-accounts`) when `verification/guest-accounts/`, this skill or a covered file changes; a pass is
remembered by the hash of `verification/guest-accounts` (`verification/model-keys.tsv`). Tools are the same pinned,
sha256-checked `tla2tools.jar` v1.7.4 and Temurin JRE as the other models (`run.sh` is a copy of the holder-idle harness).

## Fix flags and properties

The design is every flag TRUE (`FinishFence`, `AllowInTx`, `NoFallback`, `PerCall`, `GoneDeletes`, and for renames
`RenameTogether`, `FinishCanon`, `GrantCanon`, `LookupCanon`, `NoReuse`, `CutTurnsOff`); each broken row turns one off. Properties (design section 7): G1 `OwnOnly` (a guest's run never calls on an account that is not the guest's own),
G2 `NoCallAfterCut` (no call after the person is suspended or gone), G3 `CallGranted` (a call needs the grant the server
started with to still stand), G4 `NoAccountWhenGone` (a removed person has no account left), G5 `GrantNeedsAllow` (an
agent@person grant exists only while the switch is on and the person is live), G7 `RenamedTogether` (after a rename the
person's profiles and `agent@person` rows are all under one id, never split between the old and the new), G8
`OwnerCutSticks` (once the owner removes one `agent@person` row the guest cannot write it back).

| Cfg | Expected | What it shows |
|---|---|---|
| `design` (two guests), `design1` (one) | pass, all properties | the proposal holds |
| `design-ren1` (one guest, 2 renames), `design-ren2` (two guests, 1 rename) | pass | the proposal holds with renames (`design-ren2` 7.25M states, about 12 min) |
| `lookup-raw` (`LookupCanon` off) | pass | a launch keyed by an old id finds no row and fails closed: the guest loses the connector, nothing leaks |
| `fallback-hostfence` (`NoFallback` off) | pass | the host's per-call check alone stops a guest run started on the owner's account (host-made calls only) |
| `brk-nofence` (`FinishFence` off) | fail, G4 | sign-in starts, the person is removed, the late OAuth finish makes an account for a removed person |
| `brk-split` (`AllowInTx` off) | fail, G5 | the grant request reads the switch on, the owner turns it off, the write lands |
| `brk-fallback-keystdio` (`NoFallback`, `PerCall` off) | fail, G1 | a key-injected stdio server (no host call) runs for the guest on the owner's account |
| `brk-nopercall` (`PerCall` off) | fail, G3 | a run starts, the owner switches off, the running server keeps calling |
| `brk-keeptokens` (`GoneDeletes` off) | fail, G4 | remove keeps the person's own profile (the old "profiles they own are kept") |
| `brk-rename-split`, `-g5` (`RenameTogether` off) | fail, G7 (G5 when G7 is not checked) | rename moves the profile but the `agent@person` key does not follow, so a later remove forgets only `agent@<new id>` |
| `brk-late-finish` (`FinishCanon` off) | fail, G7 | the sign-in is bound to the first id; the finish files the profile under the old id, the guest's list never shows it |
| `brk-late-grant`, `-g5` (`GrantCanon` off) | fail, G7 (G5) | `myAccountUse` checks the canonical id but writes `agent@<old id>`; remove or switch-off clears only the new key |
| `brk-reuse`, `-g1` (`NoReuse` off) | fail, G7 (G4) | an id is reused: a sign-in bound to a renamed-away id finishes under another person |
| `brk-owner-cut` (`CutTurnsOff` off) | fail, G8 | the owner removes the `X@Ben` row with the switch on; Ben's next `myAccountUse` writes it back |
| `ownonly_key_run`, `ownonly_pbc_TTTT` (`AccountGrants.tla`, `ownOnly` fix) | pass (4.05M and 5.03M states, about 9 min each) | with the connectors design's new I2 a guest's `x@p` never starts a server on an owner's account: all of its A-properties hold |

Rename rules the rows demand: every writer of an `agent@person` row or a person-owned profile (finish, `myAccountUse`,
remove, switch-off) takes `canonical(id)` inside its own transaction; remove deletes by every `was` id of the person, not
only the id now; the owner removing an `X@P` row turns the share's `own_accounts` off in the same write (or is refused);
ids are never reused (rename refuses `was` ids, remove retires them); `granted()` and `decide` should key by
`canonical(person)` (raw keys fail closed, `lookup-raw`, but drop a renamed guest's connector).

Reading: `NoFallback` is the only fence for connectors whose secrets exec injects (key stdio); the host check covers only
host-made calls (sign-in, Composio). Both are MUSTs.

## Reading a failure

A row that differs from `checks.tsv` is drift or a bug, not a table to edit. `run.sh --show CFG` prints the trace: each step
is an action (`Start`, `Finish`, `Allow`, `Request`, `Remove`, `Call`, ...) with the state after it; the violated invariant
names the property above. A broken row that starts to PASS means the rule it demonstrated is no longer modelled (or the model
was weakened); a design row that fails means the change opens a path to read.

## Code to model

| Model | Code |
|---|---|
| agent@person row, no fallback for a guest (`NoFallback`) | `secrets/grants.rs` `granted`, `secrets/mcp.rs` `wanted`, `launch/mcp.rs` `merged`, the guest branch of `launch/plan.rs` `mcp_config` |
| the host's per-call check (`PerCall`) | `market/access.rs` `decide`; `market/composio.rs` per-person user ids and `composioCall`'s use of the held profile |
| the owner's switch, grant write in one transaction (`AllowInTx`) | `own_accounts` on the share row, the `myAccount*` member methods |
| OAuth finish (`FinishFence`) | the finish handler: person live and same start (epoch) as the sign-in |
| remove/leave (`GoneDeletes`) | `core/runtime/src/authority/revoke.rs`: deletes the person's own profiles, not only their grants |

Not modelled: rooms, bots, the Leave/undo stamp rules (the Leave design covers those).

## When you change covered code

1. `verification/guest-accounts/drift.sh`. Nothing listed: no work. Listed files: read each diff.
2. Decide per change: no effect on the model, the model no longer matches, or the rule changed on purpose. Update
   `GuestAccounts.tla` and the cfgs from the code, not from what makes a result pass.
3. `verification/guest-accounts/run.sh`. A row that differs is drift or a bug.
4. Only then set `SYNC` in `drift.sh` and the sync commit below.

**Sync commit:** `1cc6a39204c4efa4cd14e27ad9feae679b041bd8` (origin/main when the model was added, before the code exists).

## Map of the folder

`GuestAccounts.tla`: the model. `AccountGrants.tla`: the connectors model (rows `ownonly_*`, kept here because its two rows are the only ones with documented verdicts; `run.sh` picks the spec from the row name). `cfgs/*.cfg`: one complete cfg per row. `checks.tsv`: the table `run.sh` enforces. `run.sh`:
pinned tools and the table. `drift.sh`: sync commit and covered files.
