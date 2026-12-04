---
name: schedule-fire
description: TLA+ models of schedule firing - at most once per slot, never stacked on the job's previous turn, never for a paused job or a revoked person, expired at its deadline, a row for every slot, and busy answered to run-now or webhook callers without taking their key. Read before changing the code verification/schedule-fire/drift.sh lists.
---

# Schedule fire

Promise: a scheduled run fires at most once per slot, never stacks on the job's previous turn, never fires for a paused
job or a revoked person, expires at its deadline and leaves a row for every slot; a run-now or webhook caller told busy
keeps its key. Harm if broken: a job runs twice or not at all, runs for someone who lost access, or a webhook is lost.

Rules the code must keep:
- A fire is one transaction: the fire row (unique per agent, job and slot), the re-check, the skip when the previous
  turn is unfinished, and the enqueue with its deadline. Saving the watermark in one transaction and firing in the next
  is the broken variant `TickFirst`.
- A busy run-now or webhook writes no key, so the caller can try again.
- Claim and start need strong fairness because the core may crash any number of times; without it TLC reports a crash
  loop, which is an operations problem, not a safety one.
- `kernel/bin/kith-sched`'s tick and the cutover step share `tick.lock`, and the tick checks the tombstone under it.
  At the switch, the step stops the old tick and imports its last-fired slots, or the first core tick catches up a
  slot kith-sched already ran.

Open findings:
- A host restart loses a detached run's deadline; adopt, or the tick should re-arm it by pid and start time.
- Pruned `sched_fires` rows are never re-planned (planning looks forward only), so a reused `manual:` or `event:` key
  past its window fires again.

Run `verification/schedule-fire/run.sh`; `verification/schedule-fire/checks.tsv` says what each row shows.
