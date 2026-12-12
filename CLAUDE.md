# kith

Most rules here are enforced, not written down: CI (`.github/workflows/ci.yml`) and the kernel checks
(`kernel/tests/kith-*-check`) fail when they break, and the rule that governs a piece of code is in the comment next to
it. Read the comments in the file you change; when you change behaviour, change its comment in the same edit. Docs under
`docs/` are design records and may lag; the code and its tests win.

What no check decides:

- TLA+ models (`verification/<model>/`). If your change touches a file in a model's `drift.sh` FILES list, decide whether
  the model still describes the code. Update the model from the code (never to make a row pass), run that model's
  `run.sh`, and only then move `SYNC` in `drift.sh`. A row whose result changed is drift or a bug: say which in the PR.
  CI's model-drift job fails a pull request that touches a covered file and leaves `SYNC` where it was, unless a commit
  message (or the PR body, as of the last push) has a line "model unchanged: <model>" for that model: it still describes
  the code; say why. Most models' rows re-run only when their own inputs change (`verification/model-keys.tsv`), not the
  code, and no row can tell you the model now describes something else. What a model leaves out is the "Known gaps"
  comment at the top of its `checks.tsv`.
- Access is default-deny. A person, bot or guest gets nothing they were not granted. A new API method, run tool or
  socket verb is owner-only unless the PR says why a member or bot needs it.
- When a rule matters, write the test or check, not a paragraph. History goes in commit messages.
