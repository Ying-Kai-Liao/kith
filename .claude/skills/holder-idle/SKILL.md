---
name: holder-idle
description: TLA+ models of when a holder holding only unacked exit records ends, and when the core ends a claim its holder no longer lists. Read before changing the code verification/holder-idle/drift.sh lists.
---

# Holder idle

Promise: a holder whose core is gone for good (an uninstall) leaves in minutes, not at reboot, and a core that comes back
still ends every claim. Harm if broken: a holder that never leaves, or a claim held until the core restarts.

Rules the code must keep:
- The holder never drops an exit record to leave sooner; it leaves with its records (`Holder::should_idle_out`). A record
  dropped while the holder stays is never seen by a plain reconnect: the core ends an unlisted claim only at the first
  hello of a core generation (`open_claims`) or when a new holder instance answers (step 7 of `reconcile`,
  `claims::different_holder`). Row `gen-drop-live` fails on purpose to show this.
- An exit is recorded only after the tree is swept (`reap`: sweep, then record). Recording first lets the core ack and
  free a claim under a live writer (row `idle-broken-RecordBeforeSweep-unix`).
- A running entry or a connected core blocks the exit; idle zero (`supervise`) never exits and keeps every record.

Not modelled: the length of `EXIT_KEEP` (any bound passes; the code's is a choice, longer than a core restart). The lease
(`expire_lease`) belongs to the holder-lease skill. `WinKeeper.tla`'s `TermUnlisted` is an abstraction that ends an
unlisted claim on every link-up; the claim's end is checked only in `HolderIdleGen.tla`.

Run `verification/holder-idle/run.sh`; `verification/holder-idle/checks.tsv` says what each row shows.
