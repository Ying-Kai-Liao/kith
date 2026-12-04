---
name: registry-step
description: TLA+ model of the transcripts session-registry cutover - every SessionStart hook's record ends up newest where readers read it (the <sid>.json file, and once switched the core's session_records row), the core never puts an older record over a newer file, and spool entries never erase each other. Covered code is listed in verification/registry/drift.sh.
---

# Registry step: every hook's record ends up newest where readers read it

The transcripts cutover makes the core the only writer of the session registry, while old-kernel hooks of running
sessions still write `<sid>.json` directly. Kills, crashes and interleavings decide whether a record survives, so the
model (`verification/registry/RegistryStep.tla`) checks them, not tests. Run `verification/registry/run.sh`;
`checks.tsv` says which rows must pass and which must fail. A row that changes is drift or a bug: never edit the
table to fit.

## What is promised, and the harm if not

- `Converges`: once things settle, the newest valid record any hook handed off is in the file (and the row once
  switched), and the inbox is empty.
- `NeverBackwards`: the core never replaces the file with an older record.
- `SpoolKept`: a spool entry nobody has taken is still in the inbox.
- `BadNeverListed`: a record the core refused never shows up.

Harm: a reader sees an old pid or misses a session, so `writer()` and resume pick the wrong run.

## Rules the model relies on

- One order key everywhere: `order_key` (recordedAt, else the file's st_mtime_ns; then procStart; then arrival)
  serves the settle, reconcile, import, re-read, `export_back` and both Python drains. Every file the core writes
  carries `recordedAt`; a row adopted from an unstamped file stores its mtime as `recordedAt`. A file with no
  `recordedAt` is never "older than anything".
- Row writes are conditional. Adopting a file is the same newer-wins upsert as the record's transaction; the prune
  deletes a row only where its whole key is unchanged. Never write a row from what an earlier look read.
- After a commit, the file write is the per-sid reconcile: a file newer than the row goes into the row, otherwise the
  row goes to the file. Never write the file from the request.
- `export_back` writes a row only over an older or missing file, never "where different".
- One per-sid file lock, `live/terminal/locks/<sid>.lock`, taken by the core, the Files-mode hook write and both
  Python drains.
- Writer-mode hooks spool first (one entry name per record, not per sid), then call, and delete their own entry only
  on `recorded`, `older` or `invalid`. Not-serving, no answer or a timeout keeps the entry.
- The tombstone is guarded by the same-answer check; any re-read failure removes the tombstone. A record a prune
  removed can return through a late spool entry, which is why the guard is the step's check and not a "never
  resurrected" invariant.
- The Files-mode drains drop what the core would refuse. Both validators run the fixtures in
  `kernel/tests/fixtures/registry-records/`; keep them in step.

## Open finding

- `blind-write` fails on purpose. The core's look at the file and its rename are two steps (record, reconcile and
  prune). An old-kernel hook of the same sid that writes in that millisecond loses its record. Accepted: closing it
  needs an exchange-rename (RENAME_SWAP / RENAME_EXCHANGE) and a check of the result.

## Where code and model differ (the model allows more)

- Drains take one entry at a time under the lock; the model drains all at once.
- A hook whose spool write fails calls without a write-ahead entry: `no-write-ahead` applies to it.
- The re-read is three steps in code; a writer in between can only make a file newer.
- `prune_once` judges outside the lock, then re-checks inside; it removes the file only when it deleted the row.

## Not covered

One sid (sids are independent), record content beyond its key, the compact `startedAt` rule, more than two steps,
the readers' Phase B, and an old-kernel kith-sched pruning after a downgrade (the reconcile writes the file back).
