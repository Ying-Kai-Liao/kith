---
name: secret-cards
description: TLA+ model of secret cards (a Key or Access card where an agent asks the owner for a service's key) - the Keychain is written at most once, only while the card is open, never after a no or expiry, and a failed write leaves the card open. Covered code is listed in verification/secrets/drift.sh. Use to answer "can a key be saved twice, or after the owner said no?".
---

# Secret cards: one write per card, never after it closed

Two of the owner's devices can answer one card, the clock can expire it, and the owner can say no, all while a key
is being written. The model (`verification/secrets/Secrets.tla`) checks the order of those steps; the tests check each
step. Run `verification/secrets/run.sh`; `checks.tsv` says which rows must pass and which must fail.

## What is promised, and the harm if not

- `WriteWhileOpen`, `ClosedNeverWritten`: no key is saved for a card that was denied, expired or withdrawn. Harm: the
  owner said "Not now" and the agent gets the key anyway.
- `AtMostOneWrite`: two devices both saving would silently replace the first key or make two accounts.
- `WrittenEndsSaved`: a written key ends the card as saved; otherwise the key sits in the Keychain, the agent is never
  told, and the owner types it again.
- `FailLeavesOpen`: a failed write leaves the card open so the owner can retry.
- `GrantHasItem` (switched rows): a grant never points at a Keychain item that does not exist.

## Rules the model relies on

- Host: take the in-memory `Slot` first, then the store's write claim (`card_claim`). A no takes the same slot. Every
  closer of a secret card must respect a held slot or claim; `card_withdraw` callers skip a card whose slot is held.
- The claim pushes the card's deadline out by `CLAIM_MS` (5 min), well past the write's `TOOL_TIMEOUT` (20 s). The
  model treats "the claim keeps the sweep out" as exact; shrinking `CLAIM_MS` below the write bound breaks that.
- Core: the write and the save are one transaction (`commit`: seal, then `saved_in`, inside one claim transaction).
  That single commit is what makes a lapsed claim harmless. The pid rule (a claim held by a live pid is never taken
  over) only saves work. Never split the commit into write-then-save.
- Core: a yes to a secret card is refused; only `saved_in` spends one. `answer(allow=false)` is refused while a claim
  holds.
- On the authority tombstone `kith-auth set` writes the Keychain first, reads it back, then makes one core call
  (`people.secretSet`) that records the reference and the grant. Never core first: a crash between leaves a grant with
  no key. A lost core answer must be read back, not treated as a failure. The card's claim spans both steps.
- The core gets variable names, never a value. The value reaches only kith-auth's stdin.
- Only the owner answers a secret card (`guard` in `serve/host/src/api/roles.rs`); the invitee-access skill covers
  that, not this model.

## Open finding

- `fail-writes` rows fail on purpose. The model assumes a failed write wrote nothing, but kith-auth's `cmd_set_stdin`
  writes var by var and can be killed after saving some. The host then leaves the card open, so a later no or expiry
  shows denied while a key is in the Keychain. Accepted until kith-auth set is all-or-nothing, or the host checks
  `keys` after a failed write.

## Not covered

- One card, two devices, time as one boolean (deadline passed or not). Host restarts are not modeled (the slot is in
  memory; a restart kills the kith-auth child).
- The key store's own state. The model assumes the master key is minted once and never replaced. That holds on macOS
  (`add-generic-password` without `-U`); it is open on Linux, where `secret-tool store` replaces.
- A `release` that fails after a failed commit (the next row call frees it), and the core's Access card path.
- The value never leaving `provideSecret` for stdin is checked by `serve/host/src/cards/secret/tests.rs`, not the
  model.

## Tests of each step

`serve/host/src/cards/secret/tests.rs`, `serve/host/src/cards/props.rs` (random claim/finish/deny/sweep),
`core/runtime/src/cards/secret/tests.rs` (random provide/no/sweep/park/withdraw/crash/clock on the core),
`kernel/tests/kith-auth-secret-check`.
