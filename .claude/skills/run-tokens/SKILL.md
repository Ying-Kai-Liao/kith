---
name: run-tokens
description: Property tests that a guest run (an invited person's or a bot guest's agent run) reads nothing beyond its run token's audience - recall, memorySearch and projectId over the core's run.sock, and the card methods on host.sock. Tests are core/runtime/src/runs_props.rs and serve/host/src/runauth_props.rs.
---

# A guest run reads nothing beyond its token's audience

A guest run gets a token bound to person, agent, room, run id and the run's pid. The core mints, resolves and
answers it; host.sock asks the core (`run.resolve`) for every guest request and keeps only the card methods. If this
breaks, a guest reads another person's or the owner's memory, or reaches a write method. Unit tests check
hand-picked requests; the property tests run the real `authorize`, `resolve` and arg filters on generated token
tables, request lines and peers, with no hand model.

## Properties and where they are enforced

`core/runtime/src/runs_props.rs` (run.sock):
- P1 identity is the token's; forged request fields or args never change it.
- P2 a peer that is not the run's pid or below it gets nothing, with the same refusal text.
- P3 revoked, unknown or garbled tokens are denied; revoking one run leaves the others.
- P4 `recall_args`, `memory_args`, `project_args` allow-lists, caps and types. `recall_args` output starts with
  `--tier`, so `index` or `forget` can never be a subcommand. `project_args` allows only `--info` of the token's own
  project.
- P5 only `recall`, `memorySearch`, `projectId` are authorized, and an owner token gets none of them.
- P6 malformed lines are denied, never a panic.
- P7 pid reuse and sibling runs. P8 a reused pid or unreadable start time.
- P9 `end_people` ends exactly the named people's tokens, and room turns whose basis holds one.

`serve/host/src/runauth_props.rs` (host.sock): P1-P3, P5 (only card methods), P6, P7, and P8 "Allow once" yes is
taken by the asking run alone, once. The once rule has no core port.

## Rules the tests rely on

- Identity comes from the token alone. `authorize` and `resolve` take no env; `KITH_PERSON` is never read on this path.
- The project answered is fixed when the token is minted (from `KITH_PROJECT` in the launch env), never from a request.
- `runtools` scrubs every caller variable in `SCRUB` (`KITH_RUN_TOKEN`, `KITH_RUN_SOCKET`, `KITH_CORE_RUN_SOCKET`
  included) and sets `KITH_AGENT`, `KITH_PERSON`, `KITH_ROOM` again from the identity. `project-id --info` runs in
  process (`project_info`), never through the sh stub.
- A revoke (`people.suspend`, `removePerson`, `removeBot`) ends tokens inside the committing core call, and every
  mint, call and resolve re-checks the person and each room-basis member (`run_identity_allowed`). Undo revives nothing.
- Tokens are memory only: a daemon restart ends every token.
- Owner runs get no token, and runs that spawn helpers remove the token variables.
- The guest sandbox opens exactly `<machine>/core/run.sock`; the folder stays on denyRead (`kernel/tests/kith-guest-sandbox-check`).
- A guest shell that drops its token reads nothing: `guest_sandbox()` (home not listable) makes `_caller`,
  `guest_run`, `acting` and `bin/kith` treat a missing or owner person as no one (`kernel/tests/kith-recall-check`).
- `feedPost` is the one owner method a guest token may call, and only a room person's (`is_room_run`). Author, room
  and source message come from the token; the request supplies only the card.
- A failing property means a bug, unless the change to an allow-list or refusal text was intended: update the
  generator in the same change, never loosen the property.

## Open findings

- `people.revoke` (one agent taken from one person) does not end tokens.
- `run.mint` does not record the host generation or follow a renamed person.
- Before the authority step is switched, the core accepts ids it does not know and never retires bots; the host's
  `may_use` at launch is the fence.

## No generated test (examples only, or nothing)

- The recall SQL audience filter (`kernel/lib/kith_recall.py` `_caller`, the `WHERE` on `index_rows` and `fts`) and
  the env the core sets for the recall child: examples in `kernel/tests/kith-recall-check` and
  the core's `runsock_tools_tests`.
- The real `descends` ancestry walk (the tests inject a pid window), the socket accept loop, `grant_for`.
- `project-id`'s guest client: `kernel/tests/kith-project-id-guest-check`.
- `feedPost` for room runs: example tests only.
- A token revoked between `authorize` and the answer still answers once as its own person (no escalation).
- The OS sandbox itself, and a process with the owner's uid holding a stale token.

Bounds: 1-5 runs per table, small pools of people, agents and rooms so values repeat, 128 cases per property
(`PROPTEST_CASES=2000` for a deeper run).
