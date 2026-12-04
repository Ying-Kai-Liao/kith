---
name: holder-lease
description: TLA+ model of the holder lease - a hand cut off from its core kills its guest and bot runs itself, never an owner run. Read before changing the code verification/lease/drift.sh lists.
---

# Holder lease

Promise: a revoke is never stranded on a hand that lost its core, and owner runs are never touched (I18). Harm if broken:
a revoked guest keeps running, or an owner's run is killed. It depends on sleep, delay and reordering, so it is checked
with TLC, not with tests.

Rules the code must keep:
- The deadline is anchored on the hand's clock at the PONG for the seq a RENEW names, never at the time the RENEW is
  read. A RENEW for an unknown or older seq, or with a past deadline, arms nothing; the PONG ring is forgotten at every
  hello.
- The lease clock counts sleep (`core/holder/src/clock.rs`). `Instant` stops in sleep, and a hand on it that slept
  through its deadline runs on; the stopped-clock rows fail on purpose.
- Expiry and the kill are one step under the state lock (`Holder::expire_lease`), every frame is handled after the
  expiry check, and on waking the first step is the expiry.
- A tagged spawn needs an armed lease, else `LEASE_LOST`; unarmed counts as lost.
- A valid renewal from the newest core may restore a lost lease. That is safe only because of the ping anchor; if
  restore ever hurts, no-restore is also safe.
- The core treats a tagged run as gone only after PONG receipt + lease + its drift margin (+ kill latency), or a
  `lapsed` report.

Not modelled: clock drift (the core adds a margin), the 10 ms watcher, a holder stalled while awake.

Run `verification/lease/run.sh`; `verification/lease/checks.tsv` says what each row shows.
