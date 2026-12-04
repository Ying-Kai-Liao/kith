# kith

Most rules here are enforced, not written down: CI (`.github/workflows/ci.yml`) and the kernel checks
(`kernel/tests/kith-*-check`) fail when they break, and the rule that governs a piece of code is in the comment next to
it. Read the comments in the file you change; when you change behaviour, change its comment in the same edit. Docs under
`docs/` are design records and may lag; the code and its tests win.

What no check decides:

- TLA+ models (`verification/<model>/`). If your change touches a file in a model's `drift.sh` FILES list, decide whether
  the model still describes the code. Update the model from the code (never to make a row pass), run that model's
  `run.sh`, and only then move `SYNC` in `drift.sh`. A row whose result changed is drift or a bug: say which in the PR.
  CI re-runs a model on covered changes; it cannot tell you the model now describes something else.
- Access is default-deny. A person, bot or guest gets nothing they were not granted. A new API method, run tool or
  socket verb is owner-only unless the PR says why a member or bot needs it.
- When a rule matters, write the test or check, not a paragraph. Skills hold only judgment a check cannot make; history
  goes in commit messages.
