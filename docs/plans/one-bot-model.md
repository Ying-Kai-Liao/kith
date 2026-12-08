# Plan: one bot model, and a kernel that can carry it

Status: **in progress** (started 2026-11-03). Update the checkboxes and the log at the bottom as pieces land.
Survey this plan is built on: `docs/plans/cli-host-gap-map.md` (finished and removed; in git history).

## Decisions

- **Every bot is a kith agent.** The host's second kind of bot (a database row with `hq_agent` empty, launched by the
  host itself) is retired. Kith is CLI-first: nothing core is app-only, and nothing a bot can do needs to live in the
  host. Settled 2026-11-03 in the kith project's `decisions.md`.
- **Quick, throwaway chats go to one built-in agent, not to new agents.** A `scratch` agent ships with kith; a quick
  chat is a new thread with it (engine and model picked per thread). "Keep this as an agent" turns a thread into a
  real agent with `kith new`. No folder, repo or GitHub backup per experiment.
- **A fresh core, not a rewrite of everything.** The kernel is redesigned in Rust as the one core (one agent model,
  one secret store, one scheduler, one set of folder rules, engines over ACP), a crate the CLI and the host both link.
  It is designed fresh, not ported line by line. The host becomes a thin server over it; the apps, cloud and relay are
  kept, since they talk to the same host API. The CLI's commands and their `--json` stay the contract. It is built
  **beside** the current kernel, in a top-level `core/` folder of this repo (a Cargo workspace member the host links),
  not in a new repo: the harness needs the old kernel and the new core at the same commit, and the host links the
  crate. Nothing switches on a set day: each command moves when it is proven (see Switching over). Python keeps
  the parts that are still changing fast (packages, agent settings, people) until they settle. Settled 2026-11-03,
  instead of rebuilding the whole app.
- **Same CLI line, same result.** The new core is verified by running the same CLI lines against the old kernel and
  the new one and comparing (see Verification). The model-checked safety specs stay for what that can't see (races).
- **Engines (ACP) move into the kernel.** Detection and ACP launch for every engine, today in
  `serve/host/src/agent/backends.rs`, become the kernel crate's first big module. The CLI and the host ask the kernel
  how to run any engine.

## Why

The host is about 4x the kernel (132k lines of Rust vs 29k of Python and Bash). Features landed in the host first, so
a kith agent has half of what a bot can do and a host bot has the other half:

| | Kith agent (`hq_agent` set) | Host-native bot (`hq_agent` empty) |
|---|---|---|
| Lives in | `agents/<name>/role` (git repo) + memory, data, files | a host database row |
| Starts from | `kith <agent> --launch-json` | the host's own launch (`agent/backends.rs`) |
| Engines | 8 in the kernel; the app path takes claude and codex only | 27 over ACP |
| Tools | own skills, `tools/`, `kith auth grant` services | Marketplace connectors and skills, computer server |
| Memory | kith memory and recall | host chat memory |
| Secrets | `kith-auth` (auth.json + Keychain) | host vault (`market/vault.rs`) |
| Schedules | `kith-sched` (jobs.json) | host routines (`routines/`) |
| Versions, sharing, terminal, runs without the app | yes | no |

On the owner's Mac on 2026-11-03 all 27 active bots (21 own, 6 guests') were already kith agents, so retiring host
bots moves no user data. The work is giving kith agents what host bots could do, then deleting the host path.

## Known limits and what answers them

| Limit | Answer |
|---|---|
| The Python/Bash kernel won't run on Windows; host bots were the only kind that could | Rust kernel (track A). Releases ship macOS only today, so nobody loses anything now |
| An app-made bot becoming a full agent is heavy for an experiment; `kith backup` makes a GitHub repo per agent | Built-in `scratch` agent (C1) |
| Every bot now depends on the kernel's environment (Python, uv), which already breaks on `brew upgrade uv` | Rust kernel; meanwhile a clear "kernel unavailable" state and `kith doctor` checks in the app (C2) |
| Two launch styles per engine (one-shot adapters in `adapters/harness.py`, ACP in the host) | Engines move into the kernel crate with both styles (A2) |
| Launch overhead: `kith <agent> --launch-json` takes ~0.66 s, spread over ~3,000 Bash lines and 15 Python processes | Ported to Rust (A3). Interim if it matters first: one Python process for the whole plan, cached on unchanged inputs |
| Host memory has features the app shows (thread and row summaries, shared project memory) | Parity reached (C4): summaries, delete a file, forget a fact work on kith memory; pin, archive, clear, add entry, the per-bot shared switch and promotions are deliberately not carried over (shared project memory is the kith user layer) |
| Settings edited in the app become package commits, so they apply on every Mac | Per-Mac choices go in kith settings, like permission mode already does (B1) |

- **The core runtime design is agreed** (Kai, 2026-11-03: "The core runtime design is agreed. It changes the order of the
  plan you're following."). [runtime-design.md](runtime-design.md): one daemon with the core inside and a holder below;
  kith owns terminals but no session depends on one; the core holds conversations; Windows matters now. A4-A7 are
  replaced by M0-M5. The pure rules already in the crate (paths, engines, launch, delegation limits, claim resolve)
  become functions inside the core module, not separate switched verbs.

## Tracks

Three tracks. A and B can run in parallel; C needs pieces of both. Each step is one PR (or a few), with a CLI command
and `--json` first and the app calling it after.

### A. The core (Rust crate, designed fresh)

- [x] **A0. Core design.** A short design doc (`docs/plans/core-design.md`): the agent model, secrets, scheduler,
  folders, engines, how the host and the CLI sit on the crate, the `core/` layout, and how `kith`'s dispatcher routes a
  command to the core. Reviewed by the architect agent before A1's code.
- [x] **A0b. Differential harness.** The verification below, as a test runner, before the first module moves.
  `kernel/tests/difftest/` (README there); run it with `kernel/tests/kith-difftest-check`.
- [x] **A1. Folder rules.** One Rust implementation of where kith's folders are (`kernel/lib/kith_paths.py`,
  `serve/host/src/kernel.rs::machine_dir`, `hqmem::Layout::from_env` disagree today: `.migrated` is respected by two
  and not the third). New crate under `serve/` (name it in the PR), linked by the host, exposed to Python through the
  `kith` binary the way `kith memory check` already is. `kith_paths.py` asks it, or is checked against it in CI.
  Done when: one implementation, the three callers agree, a test proves it. Gap map #6; architect ranked it first.
- [x] **A2. Engines and ACP.** Move engine detection and ACP launch from `agent/backends.rs` into the crate. The kernel's
  harness list becomes the crate's list (today 8 in `adapters/harness.py` vs 27 in the host). An engine is the program
  that runs a bot's turns (Claude Code, Codex, Gemini CLI...), not a bot. The host drives all 27 through ACP, each one a
  table entry (command, install, sign-in), so this is one table and one launcher. One-shot runs move to ACP too, so
  `adapters/harness.py`'s per-engine code (8 hand-written paths) goes away instead of growing to 27. `--launch-json` works for
  every engine, not just claude and codex (`kernel/bin/kith`, the `launch` branch). Done when: a kith agent with
  `harness: gemini` (or any listed engine) runs in the app and the terminal.
- [x] **A3. The launch path.** `kith <agent> --launch-json` (prompt assembly, settings, MCP config, accounts) in Rust.
  Target: under 50 ms.
- [ ] **A4. Writer claims and delegation limits.** **Stopped 2026-11-03** (replaced by M0-M5 below). Done: delegation
  limits in the crate (A4-1, #650) and the thread claim resolve logic in the crate (A4-2, #652), neither switched. Per
  Kai, `threads` is not switched and the host is not moved onto file-based claim verbs, because claims move into
  `core.db` in M3.
- [x] **M0. Daemon front for the core.** Holder skeleton, platform interface, method table, principals, embedded mode,
  fencing; a Windows CI job from day one. Gets: the switched verbs through one API, and a restart that keeps a test
  process. ([runtime-design.md](runtime-design.md) section 7)
  Steps, each with its check (crates and decisions: "Execution additions" in runtime-design.md; per-step rules: [M0 build rules](runtime-design.md#m0-build-rules)):
  - M0a: `core.db`, lock, generation, claim-tx gate, embedded mode, perms and missing-db refusals, 9b rules 1-2,
    boundary check, Windows CI job. Check: switched verbs via embedded core, difftest 100%.
  - M0b (done 2026-11-03, `core/api`; types follow-up open): method table, CLI args + OpenRPC first, types follow-up, seeded from `contract.json` and the B6 `--json`
    shapes; `released.json` + break test.
  - M0c (done 2026-11-03, `core/runtime` daemon + `serve/host/src/core_front.rs`): daemon front, owner socket, version hello. Check: a difftest mode via daemon and via embedded; and until M1 a missing or crashing holder stops neither `kith serve` nor the CLI, and the release bundles `kith-holder` or the daemon runs without it.
  - M0d: `kith-holder` from herdr b63ecbd. Check: spawn/kill/reap, fencing + secret, restart keeps a test process.
    Writer lock ([runtime-design.md](runtime-design.md) section 4): one lock file per conversation in the lock
    folder (internal disk next to `core.db`, 0700), never deleted, separate from today's short-held
    `<sid>.claim.lock`; flock on Unix, LockFileEx on the same path on Windows. For every engine the holder spawns,
    kith's start stub takes it (fd CLOEXEC, so the engine's children never inherit it) before the engine starts,
    starts the engine as its child (never exec) and holds the lock to the engine's exit. Check:
    a second taker gets busy; the holder keeps it across a core kill. #663 merged without it: #669 or a follow-up
    takes it.
  - M0e (done 2026-11-04, `core/runtime` runs.rs + runsock.rs): run socket and token table, `host.sock` not switched. Check: `run-tokens` re-run.
  - M0f (done 2026-11-04, part 1 `kith-holder --stdio` and part 2 lease, #692; the TLA+ lease model, ping-anchored deadline and sleep-aware clock stay open): networked holder over SSH stdio, pairing key, reconnect/resume, generation across, lease.
  Before each switch, freeze its difftest cases as golden before Python goes (oracle rule in runtime-design.md).
- [x] **M1. Holder for terminals, opt-in.** `kith <agent> --held`, still on today's claim files (no `core.db` claims
  yet). Gets: terminals that survive closing the window, attach from anywhere, detach and come back. Test whether a
  launchd-started holder reaches the external disk here.
  Also: `--held` and `--direct` take the conversation's writer lock (section 4 of runtime-design.md) in addition to
  today's claim file, because the host's headless turns still guard only by claim files until M3; `--direct` drops
  the claim file only at M3, once headless turns take the lock. `--direct` holds the lock for its whole life,
  whether or not a core answers. Check: a `--direct` run and a `--held` run on one conversation, the second gets
  busy; an app turn on a conversation a `--direct` run holds is still blocked by the claim file.
- [x] **M2. Authority into the core** (absorbs A5, one secret store). People, grants, run tokens on the run socket
  (ancestry kept), cards, revoke and suspended rows, the sync lease, doors and their sweep, the resource gate; the
  secrets in the envelope (design 9b): one master key per machine readable only by the signed daemon, XChaCha20-Poly1305 records in core.db; the host vault and kith-auth's per-item writes move into it (the Jev key read once); `auth.json` replaced by a
  tombstone that makes old readers fail closed. Gets: one place that decides. `revoke-access`, `invitee-access`,
  `run-tokens` and `secret-cards` re-run against it.
  Also: the data import (`kith migrate` from `auth.json`, `serve.db` people/grants/vault) with the "same answer" check,
  the delete list (decision parts of `api/roles.rs`, `runauth.rs`, `market/vault.rs`, the people mirror, the host's `setPersonAccess` and `decideAccessRequest`), the
  access-verb rollback rule (`kith rollback`, no per-verb Python rollback; it keeps every revoke and every key, secrets written back as OS-store items; `kith migrate` imports `auth.json` and those items back) and the core-down list, all in
  [runtime-design.md](runtime-design.md) "Execution additions". Freeze the difftest cases as golden first.
  Owner access in M2's scope (Kai, 2026-11-03):
  - Core API methods, in the method table, for the owner to grant and revoke a person's access to an agent, with preset, mode and budget as `kith-auth member` has today. They also cover listing that access, and approving or denying an access request.
  - The generated CLI: `kith people grant|revoke <person> <agent> [--preset … --mode …] [--json]`, plus `kith people requests` and `kith people approve|deny`.
  - The app's People ticks and the access-request card call the same core methods.
  - Owner principal only. The invitee-access and revoke-access checks are re-run against it.
- [ ] **M3. Conversations.** Claims and turns in `core.db`, transcripts held, wake queue and waiters, delegation and
  children, account choice and failover, per-turn claims on warm ACP processes; the host's turn runner and terminal
  claims deleted. Gets: the core holds every conversation, any account resumes. `thread-writers` re-runs.
  Also: import from `live/terminal/*`, and the delete list (`terminal/claim.rs`, `registry.rs`, `agent/bot/turn` and
  `queue`, the claim files, `kith-kernel`'s `threads`). The writer lock stays (the claim files go, the lock files
  never do): warm ACP turns take the writer lock per turn (the holder takes it at `claimed -> running`, the stub
  holds it, released at turn end), built before the claim files are deleted. Check: a turn on a conversation held
  by `--direct` parks as busy and runs after the `--direct` run exits. The writer-lock model's round 4 (holder
  crash ± stub, leaked fd, revoke kill, park and wake, take-over) runs first. Freeze the difftest cases as golden
  first.
- [x] **M4. Schedules** (was A6). One dialect (cron dialect decision Q1 in core-design.md), routines exported: `kith-sched`
  and the host's routines as one scheduler, `kith schedule ... --json`.
  Also: import of `kith-sched` jobs and the host's routines (idempotent, `--dry-run`, snapshot first); freeze the
  difftest cases as golden first.
- [ ] **M5. The rest of the kernel in Rust** (retire-python: [plan](retire-python.md)) (was A7: packages, agent settings, people and invites, and the Python
  programs the launch still asks). Python removed module by module; per-verb `KITH_CORE=python` rollback kept until
  here. Gets: no Python in the run path; Windows owner use once the hook commands are Rust.

### B. CLI surface (Python for now, ported later)

- [x] **B0. Harness setting.** `kith <agent> set harness H [--model M]`; a Claude model never reaches another harness
  (PR #582).
- [x] **B1. Agent settings.** `kith <agent> set model|effort` beside `set harness`, all with `--json`. The app's agent
  editor calls them. A model per backup entry (issue #578). (PRs #598, #603)
- [x] **B2. Connectors and skills as grants.** `kith <agent> connect <connector>` / `disconnect`, `kith <agent> skill
  add|remove <id>`, list commands with `--json`. The install logic behind the app's Marketplace
  (`serve/host/src/market/`: MCP registry, Anthropic skills, Composio) moves behind these; the Marketplace installs onto
  an agent. Includes the Marketplace layout from 2026-11-03: a **Bots** section for shared kith agents (GitHub topic
  `kith-agent`, needs `kith market --json` and a non-interactive `kith install` preview), and today's "Agents" renamed
  **Engines**.
- B3, B4 (secrets, scheduler): moved to the core as A5 and A6 (now M2 and M4), built once there instead of merged in Python first.
- [x] **B5. Accounts and people.** `kith account add/remove` get app methods; app and bot invites get CLI commands
  (gap map #7, #8).
- [x] **B6. `--json` everywhere a client needs it** (list in the gap map), and the footguns: bare `kith backup`,
  `kith update`, `kith migrate` print usage instead of acting; an unknown word after `kith` doesn't start a run.

### C. The app makes kith agents

- [x] **C1. Built-in `scratch` agent.** Ships with kith; threads with it are the quick chats. "Keep as agent" makes a
  real agent from a thread. Never backed up or shared.
- [x] **C2. "New bot" calls `kith new --json`.** The host keeps only how a bot looks (avatar, pin, order,
  notifications). A "kernel unavailable" state and `kith doctor` checks in the app.
- [x] **C3. Engines and tools in the app go through the CLI** (needs A2, B1, B2) (PRs #635, #636, #637).
- [x] **C4. Memory parity.** Thread and row summaries and shared project memory work on kith memory.
- [x] **C5. Delete the host-native path.** The host's own bot launch, chat memory and native actor arms are removed, and
  `hq_agent` is required. Vault use (engine key slots, vault unlock) stays on purpose: a kith agent's sign-in uses it
  (`agent/bot/hq.rs`). Routines for bots moved to C6. Any host bot left on a Mac is flagged and exportable (no
  auto-convert).
- [ ] **C6. Delete the host routine runner.** Precondition: the schedules step is required on every Mac, and the
  schedules rollback refuses once there is no host runner. Then the host's routine runner, its arms and `core_cron.rs`
  go.

## Order

```
A0 ─► A0b ─► A1 ─► A2 ─► A3 ─► A4 (stopped) ─► M0 ─► M1 ─► M2 ─► M3 ─► M4 ─► M5
B1 ─► B2                  (B5, B6 any time)
C1 any time;  C2 after B1;  C3 after A2+B1+B2;  C4 before C5;  C5 last (after M2, M4);  C6 after the schedules step is required everywhere
```

First up: **A0** (core design, then A0b and A1) and **B2** (connector and skill grants in the CLI), in parallel.

## Switching over: one command at a time

- The core is built in `core/` and runs nothing real until a command is switched.
- `kith`'s dispatcher (`kernel/bin/kith`) already sends some commands to the Rust binary (`kith memory check` and the
  `kith serve` subcommands). A command is switched by routing it to the core there.
- **The rule:** a command switches when its same-CLI-line comparison is green across recent merges, so its Python side
  has stopped changing.
- New kernel features keep landing in Python meanwhile, each with CLI-line tests. Those tests join the comparison
  corpus, so the core has to match them too and drift shows up as a failing comparison.
- When nothing is left on the Python side, it is deleted.

## Verification: same CLI line, same result

Every module that moves into the core is checked by running the same CLI lines against the old kernel and the new
core, each in its own throwaway HOME and KITH_HOME, and comparing:

- **What it printed:** stdout, and `--json` compared as data, plus the exit code.
- **What it did:** a diff of the state folders afterwards (files, and rows in the SQLite stores).
- **Normalised first:** timestamps, generated ids, temp paths, ordering where order means nothing.
- **Fakes for the outside world**, as the kernel tests already do: `gh`, git remotes, the Keychain, the engine
  programs (`claude`, `codex`, ...). Nothing real is touched.
- **Intended differences are listed**, each with why (the footgun fixes in B6, the Claude-model guard from B0, ...).
  A difference not on the list fails.
- **The corpus** starts from the existing `kernel/tests/*-check` scripts and every command in the gap map, and grows
  with each bug found.

What it can't see: two things at the same moment (two writers on one thread, a revoke during a run). The TLA+ models
and property tests (`thread-writers`, `revoke-access`, `secret-cards`, `run-tokens`, `invitee-access`) stay the spec
for those, and run against the new core.

## Later (after the rebuild)

Features decided and parked, not part of any M-step above.

- **Person asks for agents.** A new access-request type where an invited person asks the owner for more agents. Built
  once in #712, parked at branch `parked/person-asks-for-agents` (3130fd77); post-rebuild (Kai, q215, 2026-11-04).

## Rules for whoever picks a step up

- CLI command and `--json` first; the app calls it. Nothing new that only the app can do.
- One step, one PR. Tick the box and add a line to the log in the same PR.
- A change that touches people, invites, secrets, threads or tokens runs the matching property checks (see the skills
  `invitee-access`, `revoke-access`, `secret-cards`, `thread-writers`, `run-tokens`).

## The `rust-rebuild` branch

Track A is built on the `rust-rebuild` branch (user, 2026-11-03, overnight mode). Other managers merge into it too.

- Track A PRs branch from `rust-rebuild` and target it; the manager merges reviewed PRs there. Nobody pushes or merges into `main`.
- No syncs from `main` (Kai, 2026-11-04: "what sync? I thought you are just working on your own branch"). `main` is merged into `rust-rebuild` once, right before the `rust-rebuild` -> `main` merge (PR #686, Kai's review).
- Rust builds run on GitHub Actions, not on the Mac (Kai, 2026-11-04: "try to run Rust builds on CI not locally"). Per PR: `gh workflow run ci.yml --repo Ying-Kai-Liao/kith --ref <branch> -f mode=check -f packages="<cargo packages>" -f os=all [-f artifact=true]` (fmt, clippy -D warnings, tests on Linux, Windows, macOS; artifact = the `kith` binary for local difftest). Locally only Python checks, difftest with a downloaded binary, and `cargo check`.
- Full `ci.yml` runs once per batch on `rust-rebuild` (`gh workflow run ci.yml --ref rust-rebuild`), not per PR. A red batch is fixed forward by the PR that caused it. A known flake reruns only the failed job (`gh run rerun <id> --failed`).
- The architect reviews each M-step PR when it opens.
- Independent packages run in parallel, one outcome per worker brief.
- `rust-rebuild` goes to `main` later through one normal PR with full CI.

## Runbook: stepping a Mac's authority to the core (G6)

For the operator (Kai), once per Mac. `kith migrate step authority` moves who may use what out of `auth.json` into the core.
The step is open (the M2-18 gates are closed); it refuses only for what it finds on the Mac, and every refusal leaves the file
as it was. `KITH_CORE_AUTHORITY` stays unset: turning the host's switch on by default is a separate decision (M2-24).

**Do not step a Mac that is in use until the switched-Mac end-to-end test has landed, and you have accepted the door bound below.**
Nothing steps by itself, and `rust-rebuild` ships to no one, but with the constant gone this line is the only guard. L1 is in: `door`,
the job tick, `ls`, `connectors`, `mcp-names` and `helper-mcp` answer from the core. The app's invite, "Link Telegram", and the chat `/link CODE` go to
the core (`people.invite`, `people.link`), and the profile writers `owner`, `share` and `browser` go through kith-auth to the core. On a stepped Mac these
still stop, all failing closed (none widens anyone's access):
- room secrets: `once put/copy` and `exec --secret` exit 3 (the core has no `once` table). Kai chose to step without it (q236): a room secret card errors and nothing is stored;
- kith-auth's people-admin writes (`member`, `person`, `bot`, `invite`, `preset`, `handle`, `link`: manage people in the app; the host calls the core directly).

**The door bound (Kai accepts it before stepping).** On the file, a guest door's start and a revoke shared kith-auth's lock, so no door could start
after a revoke reached the Mac. On a stepped Mac the start reads the core under the core's own lock while the revoke commits in the core without
that lock, so a revoke can land between the start's check and its claim. The bound is: **a door that slips in dies at the revoke's own sweep
(seconds after the commit), with the host's 60 s loop as the backstop.** The model says so: `switched-router-door` expects `DoorD2` to fail and
`DoorCutAtSweep` to pass (the sweep needs the lock the start holds between check and claim). Notes for the operator:
- **Revoke from the app.** The app's revoke runs `cut_off`, which sweeps the doors. From a terminal the spelling is
  `kith kernel core-call people.suspend` (`kith people suspend` does not exist, and `kith-auth person --revoke` exits 3 on the tombstone). It writes the
  core; the host's poll (every 3 s) sees the core's revision change and runs the host's half (`remote/core_revokes.rs`: set the person's devices aside,
  then `cut_off`'s stops and sweeps). The reconcile only narrows: **an undo is always done from the app** (a core-only undo leaves the host's set-aside in
  place). It also runs at host start and at least every 60 s. The bound is the next poll (about 3 s), then the sweep; the 60 s loop is the backstop.
- **A slow core kills doors.** (Fixed by M2(b), 2026-11-19, see the log: a call with no answer is unknown, and unknown ends no door.) The 60 s recheck called
  `kith-auth door`, which gives up after 4 s; a core read slower than that read `error`, and every running door was ended (only `held` was spared).
- Restoring D2 exactly is the doors table in the core (M2-14's `start`): done for a person's own door by M2(b); a room door and a door started before the switch keep the file path.

1. **Back up.** Copy `~/.kith/secrets/auth.json` and the core (`~/.kith/core/`) somewhere safe. (The step also keeps
   `auth.json.pre-cutover-<time>` beside the file and a `VACUUM INTO` snapshot of the core, but those are the step's, not yours.)
2. **Quiet one-time secrets.** `once` in `auth.json` holds one-time secrets that live only in the file and the Keychain. The
   step refuses while there are any ("wait until they are used or expire (at most an hour), then step"). Nothing to do but wait; an expired entry is cleared only by the host's sweep, so `kith serve` must be running for the hour to be the limit.
3. **Import again, and compare.** A core imported before handles (m0015), profiles, grants and env (m0021, m0023) or a helper's
   `since` (m0016) were kept is *stale*: it says "none" where the file says something, and the router would answer from it.
   The step refuses it with "import again". So always re-import first, with the same-answer check:
   `kith kernel core-migrate --authority --force`, then `kith migrate check authority`. It must say 0 differences. A difference
   is a finding, not something to step past: read the lines (they name the person, the profile or the agent, never a value).
4. **Dry run.** `kith migrate step authority --dry-run` prints the preflight: `once` entries in auth.json (item 7), open removals, credential records in serve.db that
   have not moved into the vault (unlock the vault in the app first), live claims or asks held by an id that is not a person.
   Each non-zero item stops the step and names its ids; fix them, run the dry run again.
5. **Step.** `kith migrate step authority`. It takes `auth.json.lock`, imports, compares again, writes the marker and the record,
   and only then turns `auth.json` into the tombstone, holding the lock to the end. If it stops half way ("auth.json changed
   during the step", a held lock) nothing was tombstoned: run it again. A crash between the record and the tombstone is
   finished by running the same command (it keeps the core's newer rows when the file is the one the step imported).
6. **Check.** `kith migrate status` says authority is switched. `kith-auth may`, `resolve`, `people --json` and `keys --json` now
   answer from the core (the same words as before); `kith doctor` says authority is switched and lists any profile that has no owner
   in the core on a service that is personal now. The writers (`access`, `helper`, `job --decline`, `set`, `grant`, `revoke`,
   `env`, `connect`, `disconnect`) need the core's daemon (`kith serve` runs it); with none they exit 3 and change nothing.
7. **Back out.** `kith rollback authority` takes the lock, writes the Keychain items back, and gives you an `auth.json` that holds
   what the core holds now (grants, profiles, env and a helper's `since` included), laid over the file the step kept. Run
   `kith kernel core-migrate --authority --force` and then `kith migrate step authority` again when you want to go forward (step 3
   again: the rolled-back file can name an owner for a profile that the core held with none, so a plain step refuses with
   "differ from auth.json" until the core is imported again).

## Log

The dated log (2026-11-03 to 2026-11-24) is in git: `git log -p -- docs/plans/one-bot-model.md`.

