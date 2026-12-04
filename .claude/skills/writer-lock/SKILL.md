---
name: writer-lock
description: TLA+ models of the conversation writer lock, the holder's claim rules and the core's claim and turn rows - one engine per conversation across crashes, leaked fds, revoke kills, park and wake and take-over. Read before changing the code verification/writer-lock/drift.sh lists, or adding a path that starts an engine.
---

# Writer lock and holder claims

Promise: one engine writes a conversation at a time, across holder and core crashes, a leaked lock fd, a revoke that
kills the lock holder, park and wake, and take-over; a claim is never over while a process of it still writes. Harm if
broken: two engines fork or corrupt one session, or a turn is silently lost. A green run proves the design; only
`drift.sh` and a re-read tie it to the code.

What the models promise (rows in `verification/writer-lock/checks.tsv`):
- At most one of a warm turn, a direct run and the take-over writer writes the conversation.
- A claimed or running turn holds the claim; every queued turn ends done or cancelled (busy parks it, a re-probe wakes it).
- The holder says "gone" only when the engine's group is empty; a claim's job becomes the writer at most once; when the
  core takes a claim as over, no process of it still writes.
- A warm process is never prompted after the transcript changed behind it, and never runs beside a registered terminal.
- Nothing deletes the lock file (a lock on an unlinked inode is a second writer).

Rules the code must keep:
- Nothing forks while holding the conversation lock: kill(2), readdir, non-blocking lock probes and process-table reads
  only.
- A spawn at or below the highest claim the holder has started for a conversation is refused, even after it was acked.
- The kill of an `ending` claim is owed again after a holder change and re-sent until the group is gone.

Open findings (rows that fail on purpose):
- A turn that `claim_in` refuses (the stopped-ask fence or the revoke epoch) stays queued for ever unless the caller
  cancels it in a transaction of its own (`c4-fenceleak`, `c4-epochleak`).
- A queued take-over may be promoted only once no live claim remains, never insert-and-hope (`c4-promoteearly`).
- A holder change ends a `claimed` take-over claim and `requeue_turn` finds no turn: the terminal entrance must retry.

Not modelled: the claims cutover step (`kith migrate step claims`), and the holder's relay bookkeeping
(in-flight takes, kept reports), which sits on top of the modelled properties.

Run `verification/writer-lock/run.sh` (`--all` adds the two slow rows).
