---
name: guest-accounts
description: Model-checks (TLA+/TLC) that a shared agent uses an invited person's OWN connector account only in that person's runs and only while the owner's switch and the person's access allow it, never the owner's account in a guest's run, and that removing or leaving deletes the person's own accounts. Use when a change touches core/kernel/src/secrets/grants.rs `granted` (the agent@person row, no fallback for a guest), core/kernel/src/secrets/mcp.rs `wanted`, core/kernel/src/launch/mcp.rs `merged`, the guest branch in core/kernel/src/launch/plan.rs mcp_config, serve/host/src/market/access.rs `decide`, serve/host/src/market/composio.rs (the per-person user ids, composioCall's use of the held profile), the own_accounts switch on the share row and the myAccount* member methods, or remove/leave deleting a guest's own profiles (core/runtime/src/authority/revoke.rs). Also use to answer "can a shared agent use a guest's own account outside that guest's runs, or the owner's account in a guest's run?".
---

# Guest accounts: a guest's own connector account, used only for that guest

Design: `docs/plans/guest-own-connectors.md` (accepted 2026-12-08). One owner, one shared agent, guests. A guest may connect
an account of their own (a person-owned profile whose tokens the host holds, or a Composio connected account under a
per-person user id); the owner has a per-share switch (`own_accounts`) that lets the agent use those accounts, and only for
that guest. `verification/guest-accounts/GuestAccounts.tla` models connect (sign-in start, OAuth finish), the switch,
suspend/undo, remove/leave, re-add, and runs that start with one account plus the host's check on each call.

## Run it

```
verification/guest-accounts/run.sh                 # all rows of checks.tsv (seconds)
verification/guest-accounts/run.sh --show CFG      # TLC's full output (the counterexample) for one row
verification/guest-accounts/drift.sh               # which covered files changed since the sync commit
```

CI runs `run.sh` (job `guest-accounts`) when `verification/guest-accounts/`, this skill or a covered file changes; a pass is
remembered by the hash of `verification/guest-accounts` (`verification/model-keys.tsv`). Tools are the same pinned,
sha256-checked `tla2tools.jar` v1.7.4 and Temurin JRE as the other models (`run.sh` is a copy of the holder-idle harness).

## Fix flags and properties

The design is every flag TRUE (`FinishFence`, `AllowInTx`, `NoFallback`, `PerCall`, `GoneDeletes`); each broken row turns
one off. Properties (design section 7): G1 `OwnOnly` (a guest's run never calls on an account that is not the guest's own),
G2 `NoCallAfterCut` (no call after the person is suspended or gone), G3 `CallGranted` (a call needs the grant the server
started with to still stand), G4 `NoAccountWhenGone` (a removed person has no account left), G5 `GrantNeedsAllow` (an
agent@person grant exists only while the switch is on and the person is live).

| Cfg | Expected | What it shows |
|---|---|---|
| `design` (two guests), `design1` (one) | pass, all five | the proposal holds |
| `fallback-hostfence` (`NoFallback` off) | pass | the host's per-call check alone stops a guest run started on the owner's account (host-made calls only) |
| `brk-nofence` (`FinishFence` off) | fail, G4 | sign-in starts, the person is removed, the late OAuth finish makes an account for a removed person |
| `brk-split` (`AllowInTx` off) | fail, G5 | the grant request reads the switch on, the owner turns it off, the write lands |
| `brk-fallback-keystdio` (`NoFallback`, `PerCall` off) | fail, G1 | a key-injected stdio server (no host call) runs for the guest on the owner's account |
| `brk-nopercall` (`PerCall` off) | fail, G3 | a run starts, the owner switches off, the running server keeps calling |
| `brk-keeptokens` (`GoneDeletes` off) | fail, G4 | remove keeps the person's own profile (the old "profiles they own are kept") |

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

Not modelled: renames (aliases), rooms, bots, the Leave/undo stamp rules (the Leave design covers those).

## When you change covered code

1. `verification/guest-accounts/drift.sh`. Nothing listed: no work. Listed files: read each diff.
2. Decide per change: no effect on the model, the model no longer matches, or the rule changed on purpose. Update
   `GuestAccounts.tla` and the cfgs from the code, not from what makes a result pass.
3. `verification/guest-accounts/run.sh`. A row that differs is drift or a bug.
4. Only then set `SYNC` in `drift.sh` and the sync commit below.

**Sync commit:** `1cc6a39204c4efa4cd14e27ad9feae679b041bd8` (origin/main when the model was added, before the code exists).

## Map of the folder

`GuestAccounts.tla`: the model. `cfgs/*.cfg`: one complete cfg per row. `checks.tsv`: the table `run.sh` enforces. `run.sh`:
pinned tools and the table. `drift.sh`: sync commit and covered files.
