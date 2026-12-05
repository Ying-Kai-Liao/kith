# kith-difftest: the same CLI line, the same result

Runs each corpus case on an OLD side and a NEW side, each in its own throwaway `HOME`, `KITH_HOME` and `TMPDIR`
(built from the case's setup, with fake `gh`, `security`, `launchctl`, `open`, `osascript`, `claude`, `codex` first on
`PATH`), and compares:

- what it printed: stdout (or `--json` as data, keys sorted), stderr, the exit code, per command line;
- what it did: every file under the side's home, kith home and tmp (SQLite stores by table rows, sorted; `*.json` as data);
- what it asked of the outside world: the log of fake calls (`fakes`).

Both sides are normalised first: the throwaway roots (`<HOME>`, `<KITH_HOME>`, `<TMP>`, `<ROOT>`), ISO timestamps,
epochs, uuids, long hex ids, plus the case's own `normalize` rules. The environment is built from scratch: nothing
`KITH_*` or `HQ_*` of the real machine reaches a run.

```
kernel/tests/difftest/kith-difftest                 the corpus; OLD = kernel/bin/kith (KITH_CORE=python), NEW = same (KITH_CORE=rust)
kernel/tests/difftest/kith-difftest --rust [--bin KITH]   also the cases marked "needs": "rust"
kernel/tests/difftest/kith-difftest --old 'CMD' --new 'CMD'   any two command prefixes (case arguments are appended)
kernel/tests/difftest/kith-difftest --case 'auth-*' --keep     some cases; keep the throwaway folders to look at
kernel/tests/difftest/kith-difftest --summary out.json         green/red per command (see below)
kernel/tests/kith-difftest-check                    self-test + the corpus, as CI runs it
```

Which side is which: `KITH_CORE=python` is today's kernel. `KITH_CORE=rust` routes a command to the core where the core
implements it (`kernel/lib/kith-core.sh`; `kernel/bin/kith` calls it for `paths` so far). The NEW side finds the Rust
program through `KITH_BIN`, which the runner sets from `--bin`, `$KITH_DIFFTEST_BIN`, or a cargo build in `$CARGO_TARGET_DIR`
/ `serve/host/target`. Cases for verbs the core does not have yet are the same program on both sides, which proves the
runner is deterministic. Or point `--new` at any other program.

## Golden corpus (access verbs)

`golden/` freezes the access verbs' cases (copies of json-auth, people, secrets-read and the seed's `auth-ls-empty-and-granted`,
plus `auth-invite-bot.json`: `kith-auth who|whois|retired|people` and the `invite` / `bot` `--json` usage errors) with what the
Python kernel printed and did, so the check survives the day authority moves into core.db and Python is no longer there to compare to.

    kith-difftest --golden golden --record      run the OLD (Python) side alone, store its facets in golden/facets/NAME.json
    kith-difftest --golden golden               replay on the Python kernel against the store (green = the record still holds)
    kith-difftest --golden golden --rust --bin PATH   replay the Rust program against the same store

Same masks as the two-sided run, plus the kernel checkout's path (`<KERNEL>`). `intended.json` is not read: a frozen record has
no side to differ on purpose, so re-record (and say why in the PR) when a change is meant. Cases are copies: editing corpus/ does
not move the golden.

### Conversation verbs (M3-0d)

`golden/` also freezes what M3 replaces: `threads.json`, `delegation.json`, `accounts.json`, `accounts-core.json` (copies of the
corpora of the same names; the threads copy masks `ps` start times and, for `threads-record-*`, the claude pid found above the
hook, which depends on the machine's process tree), `wake.json` (kith-wake: enqueue, merge, dedupe, withdraw, withdraw-person,
take, done, back, ls, status, the `[kith wake RUN]` recovery rule, waiters `ci:` / `pid:` / `at:` fired by `drain` with a fake
`gh` and a held session so no turn starts, and `deliver` with a fake `kith`) and `sessions.json` (kith-sessions: resolve, claim,
terminal, proc, sweep, release, latest, pick).

`asks.json` (M3-10d) freezes `kith-ask` as the Python kernel prints and does it: `--answer` (answer, duplicate, progress, unknown id),
`--wait`, `--to` (queued, duplicate, unknown job, no text), `--end` by session and by person (the whole tree of that person, a second
`--end` ends nothing, delivered and woken asks stay), `delegations --json`, `--cap` and `--cap-told`. All cases are `unswitched`
(`kith-ask` has no Rust side yet); the core rows they will be replayed against are `ask.open`, `ask.settle`, `ask.end`, `ask.delegations`,
`ask.record`, `ask.limits` (already covered by `delegation.json`'s replay in `core/runtime/src/asks/tests.rs`) and `ask.to`. Not recorded: an
`ask <agent> "task"` that runs an agent (needs a real engine; the open and its caps are `delegation.json`'s `check` cases), and `--bg`
(detaches a process). Intended differences of the core, to list in `intended.json` when the CLI is switched:
- `--to` to an ended or stopped ask: Python queues the message (`queued`, exit 0, "still running") and the stopped fence drops it
  later; the core refuses at send with `was stopped; ask anew` (`asks-to-after-end-python-sends`, step 1, `ask.to`).
- `--end --person P`: the core also ends the asks of P's bots when the revoke order is used (`ask.revokeEverywhere`), which Python's
  `--end --person` does only for the persons it is given.
- `--end --session`: Python's `--end` also ends the asks below the session's (36463f8b, a stopped ask ends the asks below it), so `asks-end-usage` was
  re-recorded at M3-12 (`r2` is `stopped` and `ended r1 r2` is printed); the core's `end_tree` walks the same subtree (`asks/mod.rs`), no difference left.
- `end_tree` sets `ended_ms` on answered and delivered asks too, so `ask.to` refuses a follow-up to answered `h1`/`h2` with "was stopped"
  (for an ask that was answered and not stopped: "was ended"); Python keeps them `answered` with no `ended_at`.

Extra case fields these use: `mask_keys` (names whose value means nothing: a number becomes `<EPOCH>`, anything else `<MASKED>`),
`normalize_paths` (the case's own `normalize` rules also apply to file names, for files named by an id the program makes up; two
files with one masked name are an error), and `unswitched` (text saying why the Rust side has no such verb yet). A golden replay
with `--rust` skips an `unswitched` case and prints `skip  NAME  (not switched: ...)`; `--require-switched` replays it, so it is
red until the verb exists. The Python replay always runs every case.

### Asks on the ledger (P2-3 A3)

`corpus/ask.json` (`ask-*`, `needs: daemon`) runs `kith-ask` (OLD, files) against `kith kernel ask` (NEW, the thin client of the core's `ask.*` rows)
on the same command lines: a foreground ask (answer, a failed run, a cap refusal, the hop limit, a run parked on a card: exit 3), `--bg`'s start
line, `--wait`, `--answer`, `--to`, `--end`, `delegations --json`, `--cap`, `ls`, and `AGENT@MACHINE` through a fake `ssh` (`ask-remote-*`, design
section 9, row X0). The cases run in the `--daemon` pass alone: the rows are the daemon's (a case with `"needs": "daemon"` is skipped by the plain and
`--core` passes, said out loud). Each side gets its own copy of the kernel under `{ROOT}/k` with a stub `bin/kith` (the agent: one JSON line, or a
failure, or a park), and `ask-driver.py` runs the line: `@ID` is the newest ask of `delegations --json`, `env:NAME=VALUE` words set the caller's
environment for that line (an agent asking), `seed-bg` makes a `--bg` job with a session for `--to`. The two sides keep their asks in different
places (files and `core.db`), which `intended.json` excuses as `state:*` for `ask-*`; what they print is compared exactly. Differences of the
ledger that the cases keep out of the lines (listed at the top of `core/kernel/src/ask/mod.rs`): `--answer` says `woke` for an answer whether or
not a writer holds the asker's session, `--wait` returns a row the asker's wake has not taken yet, `--to` to a stopped ask is refused at the
send, and a failed run that printed no JSON settles `lost`, not `stopped`.

### Lifecycle (M3-14 P4)

`golden/lifecycle.json` (golden only, like `wake.json`) freezes the former Python `kith-lifecycle sweep|status` (deleted in retire-python P0) and its `compact()` before `compact()`
runs claude under `kith-stub` (the conversation's writer lock). All cases are `needs: rust`: the Rust side is `kith kernel lifecycle` (`lifecycle-new.py` is its program; the Python side, `lifecycle-old.py`, is gone with the script). The former Python ran
the verbs unchanged and added `compact SID WHAT`, which called `compact()` for a session whose decision is on record, because its
refusals (`held`, `skipped`) are what a change between the decision and the claim makes of it, which a sweep cannot reach from
outside: compacted (rc 0), claude failed (rc 1, once per idle period), claude missing, folder gone, held by another claim, and
skipped (a resume cleared the decision, a new turn, Claude compacted it itself, under the floor). The claude is `KITH_CLAUDE`, a
script that logs its call and whether the claim file was there. `KITH_STUB_BIN` names no program in the frozen cases, and a fake
`kith-stub` (logs its argv, exits 75 when `<lock dir>/<key>.busy` exists, else execs what follows `--`) in the stub cases.
`lifecycle-new.py` does the `compact SID WHAT` setup in Python (the decision on record, a claim for pid 1, a resume, a new turn,
a compaction of Claude's own) and then runs the Rust program's hidden `compact SID`, which takes the idle period from the decision. The cases after
`compact()` (R5 4/4) freeze the sweep itself: sleep, end (ask, schedule, helper kinds), waiting by a wait file or a queued wake, too early,
a 5-minute cache with and without `--at-sleep`, settled and stale decisions, live and takeover claims, an unsafe id, `status`
(unknown, outstanding work), `intent`, argparse's usage errors, and the stub's other endings (claude exit 127, a lock error). The `-h` text is not
frozen: argparse words it by Python version.
Re-recorded when `compact()` moved under the stub (intended; the replay does not read intended.json): the six cases that reach claude
(`sweep-compacted`, `rc0`, `claude-failed`, `claude-failed-direct`, `claude-missing`, `sweep-twice`) gain the one stderr warning of a
run with no stub. Added then: `under-stub` (the argv), `busy` (75: outcome `busy`, no decision, again on the next sweep),
`no-stub-required` (`KITH_REQUIRE_STUB=1`: `failed` with the reason, claude not run), `bad-session-id` (an id outside `a-z0-9._-`).

### project-id (M5-2)

`golden/project-id.json` (also in `corpus/`) freezes `kernel/bin/project-id` before `kith kernel project-id` replaces it: 19 cases of the
bare form (git and non-git folders, paths with spaces and non-ASCII names, symlinks to a folder and to a repo, a remote written five
ways, a worktree and a detached HEAD, nested aliases with the longest winning, a remote beating a path), `--list`, `--info`,
`--children [--all]`, `--where`, `--root`, `--register` (parent, home, bare `--home`, existing entries keeping their fields) and
its usage errors, with loops and a missing parent in the seeded `projects.json`. They were run against the Python as `program.old` and `kith kernel project-id` as `program.new`; the Python is gone (R2), `program.old` is the stub `bin/project-id` (the same program, so a re-record proves nothing) and the frozen facets are the Python's. `kernel/tests/kith-pkg-pid-switch-check` reads which program the launch asked.
A malformed `projects.json` (`pid-malformed-projects`) is `unswitched` too: Python tracebacks, Rust prints one stderr line, both exit 1; JSON that Python accepts and serde rejects (`NaN`, `Infinity`) falls under the same difference (an intended difference; the golden replay does not read intended.json).
The guest branch (`KITH_RUN_TOKEN` set, the token alone: the core answers over `KITH_CORE_RUN_SOCKET`) is ported (`core/kernel/src/project/guest.rs`); `pid-guest-branch` is the unreachable-socket case, byte for byte what the Python printed. A fake host cannot run in a difftest case, so the protocol itself (the request line, the relayed words and codes, every way the socket fails) is `kernel/tests/kith-project-id-guest-check`, recorded against the Python before the port.

### Package resolve (M5-3)

`golden/pkg-resolve.json` freezes `kith-pkg resolve` (the launch path: `bin/kith` asks it for the pinned package dir) as the Python
kernel prints and does it: usage errors, an unknown agent, `--all`, one and several packages (role layout, plain layout, hidden and
empty folders), the snapshot (`prompt.md`, `settings.json`, `.home`, `.meta.json`, what the fingerprint skips), version pins,
`.editing` (fresh, stale, with no good version yet), the failure ladder (checks fail with a good version to fall back to, or without
one: an unchecked snapshot and its `.unchecked` note, then the second run), every check `problems()` makes, the fallback to the live
folder when the snapshot itself throws, linked third-party skills fetched from a local stand-in for GitHub (`KITH_GITHUB_GIT`), a
fetch that cannot reach its source, the commit of every good version into the agent's own repo, and the store's garbage collection.
`resolve` is not read-only: it fetches, snapshots, moves the `.good` pointer, collects old versions and commits.

How it is made hermetic:

- **The kernel.** Each case copies `bin/kith-pkg` into `home/k/bin` next to a linked `lib/` and `services/`, with its own one-line
  `PROTOCOL.md` and a stand-in `agents/scratch`, so a snapshot's `prompt.md` does not hold this checkout's protocol text. The Rust
  side runs `kith kernel pkg --kernel home/k resolve ...`.
- **`w.sh`.** One call: `$1` is a change to the agents made first (`-` for none, `a,b` for two; edit, break, pin, `.editing`, an old
  store), the rest is the line. After it, the store's listing (versions counted, their hash masked) goes to the fake log, because the
  folder names carry a fingerprint that differs per side (it hashes the agent's path and its files' mtimes).
- **Fingerprints.** Masked in text. Cases that make several versions of one agent leave the hashed folders out of the state
  comparison (`ignore`) and compare the listing instead; the others compare every file of the snapshot (`normalize_paths`).
  The algorithm itself is checked by the Rust unit tests against values the Python printed.
- **Python's own error texts.** An `invalid JSON (...)` reason is Python's `json` wording (`Expecting value: line 1 column 1 (char 0)`);
  the Rust side takes it from `secrets::pyjson::error_of`. Git's own words in a failed fetch are masked.
- **The must-ask judge.** `kith_guard.must_ask_rule` is Rust (`core/kernel/src/launch/judge.rs`); `golden-lib/guard-must-ask.json`
  freezes the Python's answers and `kernel/tests/kith-guard-golden-check` reruns its generator to catch drift.

### Schedules (M4-0)

`golden/sched.json` freezes `kith-sched` before M4 replaces it (39 cases, `unswitched`: "kith-sched has no Rust side yet"):
`ls` / `log` / `--json` (empty, mixed jobs, a table of 26 cron strings read through `ls --json` at three clocks), unreadable
`jobs.json` files, `add` (also as a replace, with `-m -e -H`, as a person, from an app run's outbox), `pause` / `resume` / `rm`,
`run` (while running, as a person, as the owner, a refused person), and `tick` at fixed clocks: a job due, the first tick with no
state, not due yet, catch-up after a sleep under a day (one run) and over a day (only what fell in the last 24 h runs), the edge
of that day, paused, bad cron, a run still going inside 6 h (skipped) and past it, a refused / revoked / unknown person, `0` and `7`
as Sunday, day-of-month together with day-of-week, the `@` macros, corrupt state, two agents, an epoch clock, the hourly prune.

How it is made hermetic:

- **The clock.** `kith-sched` takes `KITH_SCHED_NOW` (ISO local time or epoch seconds); unset it reads the real clock, and the runs it starts
  do not inherit it. Every tick case ends with `log --json`, so its result can be read without `state.json` once that moves to core.db. Each
  case line is `[CLOCK, ...verb]`, because one case needs several clocks: `w.sh` (written by the case's setup) exports it and
  runs the program. It starts `kith-sched` from a copy of the kernel's `bin/` in `home/k/` (so the tick's helpers resolve there)
  with `lib` linked, and on the Rust side runs `"$KITH_BIN" kernel schedule` (`KITH_CORE=rust`) with the same line. Whoever
  builds the Rust verb makes it honour `KITH_SCHED_NOW` and look for `kith`, `kith-ask` and `kith-wake` in `home/k/bin` (an
  env var of its own), as the Python tick calls `KITH/bin/kith-ask --sweep` and `KITH/bin/kith-wake drain`.
- **Side effects.** Those three are stand-ins in `home/k/bin`: `kith-ask` and `kith-wake` log their call to the fake log (so
  every tick shows `kith-ask --sweep` and `kith-wake drain`, never run), `kith` logs who the run was for (person, via, job, model,
  effort, harness) and a job called `slow-*` stays running until `home/.release` exists, which is how "still running" gets a live pid without a
  timer. A case ends such a run with the step `["-", "release"]` (handled by `w.sh`, not by `kith-sched`). `w.sh` waits for
  each started stand-in to have written its record, and numbers the runs' outbox folders (named by the nanosecond) `-n1`, `-n2`.
- **Masks.** `pid` (a key), the traceback line numbers and `(pid N)`; ISO times are kept readable (`2026-11-03@08:30`, a case
  `normalize` rule ahead of the generic `<TS>`), because the clock is the point. `auth.json` is left out where a revoke
  stamps the real time into it.

Recorded as today's behaviour, bugs included (a golden is not a spec; fix them in M4 and re-record with a reason):
`kith-sched log` in text mode crashes with `UnboundLocalError` (the name `log` is assigned later in `main`); `ls` of a job with
no occurrence in 366 days (`0 0 29 2 *`) prints `bad cron: 'str' object has no attribute 'strftime'`; the 6 h rule compares
`at` (minutes) with an ISO string that has seconds, so a run exactly 6 h old counts as old. Daylight saving (cases
`sched-tick-dst-*`, `TZ=Australia/Sydney`, epoch clocks): kith-sched works in local time without a zone, so a job inside the
skipped hour fires at 03:00 as `caught up after sleep` (02:30 never happens), and in the repeated hour the tick at the second
02:00 is `clock behind` and returns, then 02:01 on runs again: a `30 2 * * *` job fires twice, once per pass. (The stamps stay
right: an epoch clock keeps the second pass's fold.)

`fixtures/routines-next.json` freezes the host's routines timing (`serve/host/src/routines/schedule.rs`): 132 rows of
`Trigger::next(after)` (Cron in many IANA zones and across DST changes of New York, London, Sydney and Lord Howe, Interval,
Once, Webhook / Event) with its `validate` verdict, and `Trigger::advance(due, now)`. The Rust test
`routines::schedule_golden::routines_next_fire_times_are_frozen` (run by CI's `-f packages="kith-serve"`) fails when any answer
changes. Re-record on purpose: `KITH_RECORD_ROUTINES_NEXT=1 cargo test -p kith-serve --bin kith-serve schedule_golden`, and say why in the PR.
Note that the host rejects the `@` macros (it needs five fields) while kith-sched accepts them; M4 has to decide, the fixture records both.
The fixture lives in `fixtures/`, not `golden/`, because the golden loader reads every `golden/*.json` as a list of cases.

Bug included on the host side, fixed by #765 (main, `0f1d5968`): `30 1 * * *` in America/New_York, `next` after 2026-11-01T06:00Z
(01:00 EST, the second pass of the repeated hour) used to answer 05:30Z, which is *before* `after` (croner picks the earlier, EDT,
reading of 01:30), so a missed fire left a due time in the past. The host now answers 06:30Z (never at or before `after`); the
fixture was re-recorded for that, and the `advance` row that showed the bug changed with it. M4's Trigger must keep the same rule.

### Cost (M5-1)

`golden/cost.json` freezes the verbs of `kith-cost` that the launch and the apps call: `limit` (text, `--json`,
`--sh`), `spent`, `usage --json`, `agent NAME --json`, `members`, `bots --json`, `sync`, and the usage text. The cases are
`needs: rust` with `program` set and `bin_both`. They were recorded against the Python `kith-cost` as `program.old` and `{BIN} kernel cost --kernel {KERNEL}` as
`program.new`; the Python is gone (R2) and so is the stub `bin/kith-cost`, so `program.old` is now the same program line as `program.new`
(a re-record proves nothing) and the frozen facets are the Python's. There is no `corpus/cost.json` and no `cost` line in `lib/core-switched.txt`. Ledgers are built from transcripts (`home/.claude/projects/**`, with
subagent `.meta.json`), a hand-written `cost.db`, the bridge's `state.json`, an extra Claude account, `settings.json` limits and an `auth.json`.

**The clock.** `kith-cost` takes `KITH_COST_NOW` (ISO local time or epoch seconds; unset it reads the clock) for the calendar month, the
periods, the forecast and the limit's month. Cases pin it with `TZ`, including Sydney across the daylight-saving start (a month's midnight keeps
the offset of "now", as the Python does), New York, Lord Howe, December and February. `tag` and `record` keep the real clock.

R2 added the rest: `cost-text-*` (`today|week|month|all`, `agents`, `agent NAME` as text, `people`, `session`, `csv`, the usage errors),
`cost-tag-*` (the SessionStart hook: every env variable, empty-but-set values, replays, an old ledger, odd stdin) and `cost-record-*`
(`adapters/harness.py`'s row). The text reports start their periods from the real clock (Python's `since_of` ignores `KITH_COST_NOW`), so
the cases that depend on it (`cost-text-relative-*`) seed rows with sqlite's `strftime('now', '-N days')` and mask days and times; the fixed-date
cases use `all`. Tag/record error texts after `kith-cost tag: ` are masked (`<E>`): Python's exception wording is not frozen, one stderr line
and exit 0 are. Left out on purpose: reports on a NULL project, a model-less row in `agent NAME`, NULL output tokens (the Python
raises a traceback; the core prints a line). A pace so small that a limit lies years away makes the Python's `forecast` raise `OverflowError`; no case records
that traceback, and the core answers "stays under" (unit test `a_tiny_pace_never_reaches_the_limit`). This is the one intended
difference of the port: the Python raised, the core does not.

### Settings (M5-4)

`golden/settings.json` (also in `corpus/`) freezes the command line of `kernel/lib/kith_settings.py`: the reads (`KEY`, `KEY AGENT`,
`call_model`, `accounts`, `pin`, `limit AGENT`, `delegation.chain_cost_cap_usd`, `cap`, `reads-others`, `network-open`) against no file, an empty or
malformed one, old-format keys, retired modes, explicit `[]` accounts and invalid values, and the writes (`set permission_mode|call_model|at_limit`,
`set limit`, `set delegation.chain_cost_cap_usd`, with and without `--json`, on files that can and cannot be used). A case's last
snapshot is the settings file itself, so every write is compared as parsed JSON, not byte for byte (keys in file order are not compared; the unit test `write_bytes_are_pythons` holds the exact bytes, and the
unit tests and `write-keeps-key-order` hold the order). The cases are `needs: rust` with `program` set (`lib/kith_settings.py` against
`{BIN} kernel settings --kernel {KERNEL}`), not `unswitched`: the Rust side exists, only the switch (a `settings` line in `lib/core-switched.txt`) is not
made. Case names differ by more than case (the facet files are named after them and macOS folds case).

Not covered: a settings value the Python crashes on (`KEY AGENT` of a list that holds a non-string prints a traceback there, a short line
and exit 1 here), a caps file that is not UTF-8, a JSON text only Python reads (`NaN`, `Infinity`: the Rust reader treats the file as unusable).

### Permit (M5-5, slice 1)

`golden/permit.json` (also in `corpus/`) freezes the four command-line verbs of `kernel/bin/kith-permit`: `issue AGENT SESSION PID`
(the ask token from the host's loopback API), `denied --dir DIR` and `once --dir DIR` (the auto-mode hooks and their one-shots) and
`apply SETTINGS_FILE` (the access a guest's launch adds, `kith_guard.apply_grants`). The stdio MCP server and its tools are the next
slice. The cases are `needs: rust` with `program` set (`sh w.sh py KERNEL` against `sh w.sh rs BIN KERNEL`, which runs
`kernel/bin/kith-permit` or `{BIN} kernel permit --kernel {KERNEL}`), not `unswitched`: only the switch (a `permit` line in
`lib/core-switched.txt`) is not made.

How it is made hermetic:

- **The host.** `w.sh` (written by the case's setup) takes `MODE STDIN VERB ARGS...` per line and starts `fh.py` first: `ask:NAME` /
  `run:NAME` is a Unix socket (`KITH_ASK_SOCKET` / `KITH_RUN_SOCKET`) that answers `replies/NAME` with one line and hangs up (a name
  with no file: it hangs up without a word), `http:NAME` is the loopback API on a free port (`KITH_SERVE_PORT`; the file's first line
  is the HTTP status, the rest the body), `deadask` / `deadrun` / `deadhttp` point at a place nobody listens. Every request the stand-in
  reads goes to the fake log (`host-sock ...` / `host-http ...` with the serve token's header, the JSON sorted), so the request body
  each side sent is compared too. Tokens in the cases are made-up words.
- **STDIN.** A name in `in/` (the hook payloads), or `-`.
- **One-shots written by Python.** `permit-once-python-keys` writes its files under the names the Python `once_key` gives (the generator
  imported the Python function), so the Rust `once` is checked against hashes Python made: key order, `description` of Bash only,
  non-ASCII (`ensure_ascii=False`), floats, big numbers, nested lists. File times in the cases that need an old file are set with `touch -t`.
- **Not recorded** (platform-dependent or not Python's text): the host-down path that restarts the launchd job (it only runs on macOS:
  `permit-issue-down-restart-fails` records the refusal with a `launchctl` that fails, which reads the same on Linux; the sequence
  `print` -> `bootstrap` -> `kickstart -k` and the wait for the port are a Rust unit test with a fake `launchctl`), `issue` with a
  pid that is no number (Python dies with a traceback; Rust prints its last line), a payload that is not UTF-8, and a command line
  that is no verb but has MCP messages on stdin (the server: see "Permit MCP server" below).
- **Settings files of an odd shape.** `permissions.deny` that is a string, `filesystem` that is a list and so on make Python raise
  inside `apply_grants`; the cases record its message (`could not add the granted access (...)`) for the ones named in
  `permit-apply-settings-files`.

### Permit MCP server (M5-5, slice 2)

`golden/permit-mcp.json` (also in `corpus/`) freezes the stdio MCP server of `kernel/bin/kith-permit` (no verb; the permission
prompt tool of every `claude -p` run): 62 cases, 137 steps. Each step feeds one file of JSON-RPC lines (`in/`) to the server and
compares the replies, the exit code and every request the stand-in host read. The cases are `needs: rust` with `program` set (`sh w.sh
py k` against `sh w.sh rs BIN k`), not `unswitched`: only the `permit` line in `lib/core-switched.txt` is not made.

- **The handshake.** initialize (version echoed, defaults, odd params), ping, unknown methods, notifications, every shape of `id`
  (echoed as it came, ASCII-escaped), blank and broken lines, `tools/list` under six environments (no host, owner run, guest run,
  person only, token without socket, empty values).
- **approve.** allow (the input back exactly as asked, key order kept), deny with and without a message, `waiting` (the ask is parked
  in `<state>/live/ask`), error replies of every shape, a host that is down, no token, the guest's pair before the owner's, the same
  `tool_use_id` twice (two cards: it is not forwarded), malformed requests.
- **request_access / request_secret.** a path or a domain (both or neither refused), `write` only for `true`, every reply shape; the
  host refuses secrets and rule W, the tool relays its words.
- **report_bug.** scrubbing (token, bearer, password, card number, email, home folder, private words, a person's name and handle),
  the card with the draft, `gh` fake (similar issues, a create that fails on labels or otherwise, no `gh`), allow versus every other
  answer, the same draft twice (filed once), odd arguments. The inputs hold no token-shaped text: `w.sh` fills `@GHTOKEN@`
  and `@APIVALUE@` from words it splits (`gh""p_`), so the corpus and the golden never hold one. The draft's OS, the kernel's short
  sha and the draft's id are masked (they differ per machine).
- **ask_helper.** `w.sh` builds a kernel folder (`home/k`: copies of `kith-permit` and `kith-auth`, `lib` linked, a stand-in
  `kith-ask` that does what the launch does: `kith-auth resolve --take-once`, and tells the fake log who it ran as and whether
  an ask token came along). Granted (no card), not granted (a card: yes, no, waiting, error, host down), "just this once" (the host's
  side effect, `replies/NAME.do`, writes the grant before it answers yes; the second call asks again), "always" (the second call
  does not), revoked while the card waits, revoked before, a person who may not use the caller (no card), the caller itself,
  `kith-ask` failing in every way, the 20000-character limit, the 2000-character task in the card, no guest environment. The real
  `kith ask` (an engine run) is not in the harness; the stand-in's access check is the real `kith-auth`.
- **run_door.** a real `capabilities.yaml` with a lockfile, `kith-auth` for the tick: not ticked, another version (the lockfile
  changed after the tick), ticked but not prepared, held (this Mac out of sync), revoked, the card answers, the prepare card (what it
  downloads), a folder outside the person's slice, bad names, no capabilities. **Not in the golden:** a door that goes on to run
  or prepare. `kith_door.run` / `prepare` need `sandbox-exec` (macOS only) and the owner's node, so the outcome differs per
  machine. They are Rust unit tests with a fake Python (`permit/mcp_tests.rs`), and were run for real on a Mac through the Rust server
  (the stub door of `kernel/tests/kith-guest-door-check`). A path that differs from its real path only in case also reads differently
  on a Mac (`in_slice` folds case there) and is left out for the same reason.
- `mask_keys` hides the times `kith-auth` writes into `auth.json` (`since`, `at`, and the helper names under `helper_once` /
  `helper_since`): each side's setup runs at its own time.

Where the Rust differs from the Python (none is in the golden; `intended.json` needed no entry): a message whose `params` /
`arguments` is no object makes Python die with a traceback (exit 1); the Rust prints the last line (`AttributeError: ...`) and
exits 1. `NaN` / `Infinity` in a message parse in Python only. A lone surrogate escape (`"\ud800"`) parses in Python; serde refuses it,
so the reply is a parse error with id null and the caller's own id is never answered. An integer above `u64` is echoed back as a float.
Bytes on stdin that are no UTF-8 end Python with a traceback (`UnicodeDecodeError`); the Rust decodes them lossily and goes on. A
`ValueError` raised inside a tool becomes a `-32700` reply in Python (`kith-permit`'s catch around the call); the Rust has none to
raise. None of the four was made identical: each needs a hand-written JSON reader (or serde's `arbitrary_precision`, which every
crate of the workspace would share), for input a Claude Code client does not send. A lone `\r` is not a difference: Python's stdin
splits lines on `\n` only, and `mcp-stdin-lone-cr` pins that for both sides (two objects joined by `\r` are one parse error; `\r\n`
and a trailing `\r` are whitespace). A Python helper that fails (scrubbing, a door) is a short message here where Python would raise.
A killed (`-9`) server leaves a running door's supervisor behind in Rust for at most 0.5 s (the helper `python3`, which stops the door
itself when its parent is gone; `kernel/tests/kith-guest-door-check` kills a Rust server mid-door and waits for it); in Python the
sweep ends it. The door's cards, its helper calls and the `python3` lookup use the guest-scrubbed environment, as `kith-permit` does
(`permit/scrub.rs` is `kith_paths.guest_scrub`). The Python helpers get their request on stdin, so the unscrubbed report is never on
an argv.

### Room ledger (M5-7)

`golden/room-ledger.json` (also in `corpus/`) freezes `kernel/bin/kith-room-ledger pre|post --agent A --home DIR`, the
Pre/PostToolUse hook for Write, Edit and MultiEdit (11 cases): the argument shapes it silently ignores, `post` (first write, narrowing,
another room, no room, messy member lists, owner flags, a channel run, a guest run with `KITH_RUN_TOKEN` set, which the hook does not
treat differently), `pre` and `post` in pairs (pre twice, post without pre, an entry already there, a directory, links), which paths count
(outside `memory/`, `rooms/<id>` only, bad ids, `..`, links in and out, a `memory` that is itself a link, a relative or empty path, a
NUL), the hook JSON on stdin (empty, not JSON, not an object, a `tool_input` of any type, truncated, two documents, duplicate keys,
escapes), ledgers as they are found (missing, empty, corrupt, not an object, entries that are not lists, lists `sorted()` cannot sort,
`ledger.lock` or the ledger itself being a folder, the ledger folder being a file), the state folder (a file, or derived from the
home), homes and agents (missing home, `.`, `""`, trailing slash, ids), and eight hooks at once on one ledger (the lock).
The cases are `needs: rust` with `program` set (`sh w.sh py KERNEL` against `sh w.sh rs BIN KERNEL`, which runs the Python or
`kith kernel room-ledger --kernel KERNEL`). Switched since R2: the launch registers the Rust call as the hook when the
`room-ledger` line is there and the program lists the module (`launch/settings.rs`, `kith_core_bin` in the bash launch), and
`kernel/bin/kith-room-ledger` is a stub. The Python is gone, so `corpus/room-ledger.json`'s old side (`py`) is that stub forwarding to the
same program (a re-record proves nothing); `golden/room-ledger.json` and its facets are the Python's record, replayed on the Rust side only
(`--golden ... --rust`). The `room-ledger` line no longer rolls anything back: it only picks the program hook over the stub. `w.sh`: the second word of a run line is a file
in `e/` of `KEY=VALUE` lines exported first (`-` for none) and the third a file in `in/` for stdin (`par`: eight runs at once on
`in/p1..p8`). Every run exits 0 and prints nothing, so the facts are the files: the ledger (parsed, so key order and spacing are not
compared; the unit tests of `core/kernel/src/room_ledger` hold the exact bytes), its `.lock`, and the leftovers (`.tmpPID`, ignored).

Where the Rust differs from the Python (not in the golden): JSON only Python reads (`NaN`, `Infinity`, an integer past 64 bits
in a ledger or in the hook input: the Rust treats the document as unreadable, so a ledger holding one starts over and a hook input
holding one records nothing); a stdin that is not UTF-8 (Python decodes with the locale's error handler); a path that is not UTF-8.
How `sorted()` fails on a list of lists is checked pairwise here, where the Python only meets the pairs its sort compares.

## Per-command summary

`--summary FILE` (`-` for stdout) writes `{"commands": {"<command>": {"green": bool, "cases": {"<case>": "same" |
"intended" | "differs" | "error"}}}, "stale": [...]}`. A command is green when all its cases are same or intended. The
command of a case is its `command` field, else the first word of its first line. A command switches to the core when
it has been green across recent merges; the history is kept by whoever stores these summaries (CI artifact).

## Adding a case

Add an object to a file in `corpus/` (a list per file). Fields:

| field | meaning |
|---|---|
| `name` | unique |
| `command` | which command it is evidence for (default: first word of the first line) |
| `setup` | steps: `{"write": path, "text": ..., "mode": "755"}`, `{"mkdir": path}`, `{"link": path, "to": target}`, `{"sqlite": path, "sql": ...}`, `{"fake": "gh", "script": "#!/bin/sh..."}` (a program of your own ahead of the shared fakes), `{"run": [argv], "cwd": ...}` (e.g. `git init`). Paths are relative to the side's root (`home/`, `kith/`, `tmp/`); `{HOME}`, `{KITH_HOME}`, `{TMP}`, `{ROOT}` in text, targets, scripts and args are that side's own paths |
| `run` | list of command lines, each a list of arguments after the program (`["auth", "ls"]`) |
| `env` | extra environment (values may use the `{...}` paths; `null` leaves a variable out, e.g. the default `KITH_HOME`) |
| `stdin` | text for stdin (default: empty, never a TTY) |
| `cwd` | folder to run in, relative to the root (default `home`) |
| `normalize` | extra `[regex, replacement]` pairs, applied to every text of both sides |
| `ignore` | regexes of state paths to leave out (e.g. `"/logs/"`) |
| `sort_lists` / `sort_lines` | order means nothing: sort JSON lists / stdout lines (and the log of fake calls) |
| `stderr` | `false` to leave stderr out |
| `json` | `false` to compare stdout as text even when it parses |
| `program` | `{"old": [argv...], "new": [argv...]}`: the program a side runs instead of `kith` (the case's lines are appended), for a verb the router does not reach yet, e.g. `python3 {KERNEL}/lib/kith_accounts.py` against `{BIN} kernel accounts`; `{KERNEL}` is the kernel folder, `{BIN}` the Rust program |
| `needs` | `"rust"`: only run with `--rust` or `--new` |

Never put a bare `kith backup`, `update` or `migrate` in a corpus line unless acting is the point of the case; `kith
serve` must not start a host (use `help`/`status`-like lines). Everything is a throwaway home, so acting is safe, but
launchd, the Keychain and the network are fakes only.

Git noise: `.git/index`, `.git/objects/*`, `.git/hooks/*` and `.git/config` are never compared (they vary with the runner's git version and OS, not with kith); HEAD, refs and logs are. See `GIT_NOISE` in `kith-difftest`.

## Intended differences

`intended.json` is a list of `{"case": glob, "facet": glob, "why": text}`. Facets are named `stepN.exit`,
`stepN.stdout` / `stepN.json`, `stepN.stderr`, `state:<path under the side root>` and `fakes`. A difference that
matches no entry fails. An entry that matches no difference in the cases that ran is reported as `STALE` and fails the
run, so the list shrinks when a difference goes away (an entry with `"daemon_only": true` is checked for staleness in the `--daemon` pass alone, where its cases run). Every entry needs a reason (a ticket, a B-step of the plan).

An entry may carry `same_after`: `{"old": [[pattern, replacement]..], "new": [..]}`. It then excuses only the difference those
rewrites explain: each side must have something to rewrite (so each side still shows which form it took), and the two texts must be
equal once rewritten. Use it when a case masks two forms to two tokens (the SessionStart hook of the session registry:
`<SESSIONSHOOK-PYTHON>` on OLD, `<SESSIONSHOOK-RUST>` on NEW); a second difference in the same facet still fails.

## Self-test

`selftest.py` checks the runner itself: the same line is the same, a deliberately different NEW side fails with a diff,
the same difference listed as intended passes, an unused entry is stale. Run by `kernel/tests/kith-difftest-check`.

### launch-exec (retire-python P1-12 R3a)

`corpus/launch-exec.json` has two kinds of case. `launch-exec-owner-*` (R2) compare what the bash entry's `claude` arguments and account
variables are with what `kith kernel launch AGENT --plan-exec` says they will be. `launch-exec-run-*` (R3a) compare the whole one-shot:
OLD is the bash body (`kith AGENT task`), NEW is the program running it in one process (`kith kernel launch-exec AGENT --kernel DIR task`), with a fake
`claude` that prints its arguments (the long prompt is one word), the settings and MCP files it is pointed at, the environment that carries the
run's state, its pid, and whether the claim on its session names it; a fake `kith-stub` that prints the lock arguments and runs what follows `--`.
Both sides run with `KITH_CORE=rust` (the hooks are the program's on both) and the claim files are compared with their pids and session ids masked
(`normalize_paths`). The line `launch-exec` in `lib/core-switched.txt` has been on since R4, so the harness runs the OLD side of every `launch-exec-*` case from a copy of the
kernel folder without the line (`old_kernel()` in `kith-difftest`; its path is `<KERNEL>` in every facet), and the selftest fails if OLD's kernel folder still
routes a one-shot to `kernel launch-exec`. The goldens are unchanged by that. The router itself is proved by `kith-run-kind-check`,
`kith-owner-launch-check` and `kith-launch-once-race-check`, which run with the line on and with a copy without it, and by the rollback rows `(a)`, `(b)` and
`(c)` of `kith-direct-lock-check` and `kith-held-check`. Not here: a fake host (the run socket's `consumeAccess` and `issueAskToken`), so a guest's grants are compared with no answer.


### launch-exec-term (retire-python P1-12 R3b)

`launch-exec-term-*` in the same corpus file compare an interactive run (no task) the same way: OLD is the bash body (`kith AGENT [flags]`), NEW is
`kith kernel launch-exec AGENT --kernel DIR [flags]`. A case with `"pty": true` runs each side with a pseudo-terminal on all three ends (what a
terminal run needs), so stdout and stderr are one stream and the case sets `"stderr": false`. The fake `claude` is the launcher's child here, so it
reports its parent (`ppid`) and whether the claim names that parent. `--held` is compared where no holder answers (the fallback and its one line);
the real daemon, holder and attach client are `kith-held-check`, which also runs with the line switched on (`KITH_LAUNCH_EXEC=on`, as
`kith-terminal-flags-check` and `kith-direct-lock-check` do).
