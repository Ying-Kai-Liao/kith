# The engine layer: every Kith feature, whatever the harness

Status (2026-12-23): Kai said to build phases 1-3 on 2026-12-23 ("Run it for me"), with model tiers and apps that read
the engine table. Phases 4-5 are **not agreed** and need the architect's redesign. Phase 6 is not started. Nothing below
is built unless it says "exists". Code facts are at `origin/main` `9e42b5ff5`; line numbers are hints only.

Kai, 2026-11-26: "I think the proxy layer should be able to work with multiple harnesses", meaning the engine/adapter
layer: the code that starts and talks to Claude Code, Codex, an ACP adapter or Hermes. Kai, 2026-12-23: "Why not able
to use codex easily? able to use other harness?"

Fixed decisions: Hermes runs outside bypass are refused (2026-11-27, #1210) and the refusal is not loosened; guests stay
on Claude; the aim is full support on Claude and Codex, and task and chat support on the rest; a capability table and a
few drivers, not a trait per engine. Windows was dropped on 2026-11-30.

## 0. Why it drifts today

`core/kernel/src/engines.rs` (exists, 1,161 lines) is a table of 28 engines. Callers mostly do not ask it: they compare
names. What a person sees:

1. **A host chat on Codex or any other non-Claude engine never sends the model.** The launch prints `model`, the host
   puts it only in Claude's `_meta` (`agent/hq.rs` `Launch::meta`), and `hq_params` sends nothing for other engines. The
   agent's model, a backup entry's model and a quick chat's picked Codex model are all ignored in chats.
2. Changing an agent's harness drops its model, and `kith AGENT set harness` knows only 7 names (`kith-pkg`
   `harness_names`).
3. The apps' pickers offer a hard-coded Claude and Codex.
4. A follow-up set from a chat takes the bot's `backend`, which is always `claude` for a Kith agent (`hub/hq.rs`
   `new_bot`), so a Codex agent's follow-up fires on Claude (`followups/source.rs` `app_chat`, line 81).
5. The table itself is wrong in places: `interactive` is true for pi, opencode, qwen and antigravity, which have no
   terminal session.

## 1. Inventory

Classes: **a** capability question, moves to the table in phases 1-3. **b** per-engine driver code or data that rightly
names its engine. **c** accounts and login. **d** phases 4-5 or guests; leave alone. Test modules, `*_tests.rs`,
`*_props.rs` and test rigs also name engines (e) and are not listed.

### 1a. Capability questions (move)

| File | Function (line) | Question |
|---|---|---|
| `core/kernel/src/engines.rs` | `session_modes` 135, `refuses_unbypassed` 162, `allows_granted_mcp_asks` 177, `serves_guests` 257 | already table functions; move to `caps.rs` |
| `core/kernel/src/launch/plan.rs` | `plan_in` 1159 | can a host launch this engine (`!= claude && != codex` then needs an ACP row) |
| same | `plan_in` 1171 | `harness != "claude" &&` in front of `serves_guests` (redundant) |
| same | `plan_in` 1039 | Claude model name guard (the model tiers section replaces it) |
| `core/kernel/src/launch/exec.rs` | `feed_wanted` 730 | does a task get the Feed token in an MCP entry (codex only) |
| `serve/host/src/launch_cmd.rs` | `harness_of` 110, `print_settings` 145 | second copies of the harness rule and the 1159 gate (diagnostic verb) |
| `serve/host/src/detached/core_ask.rs` | `is_claude` 98, `harness_of_agent` 344 | alias rule; second harness reader |
| `serve/host/src/cards/resume/wake_clock.rs` | `way_of` 154, `harness_of_agent` 222 | alias rule; third harness reader |
| `serve/host/src/runonce.rs` | `acp_command` 49, `cannot_hold` 92 | has a one-shot; holds without bypass |
| `serve/host/src/agent/bot/hq.rs` | `start_refusal` 79 | holds without bypass |
| `serve/host/src/agent/hq.rs` | `runnable` 97, `ThreadEngine::ask` 133 (`thread_engine` 118) | can the host run it (already asks `has_acp`) |
| `core/kernel/src/settings/mod.rs` | `valid_call_model` 391 | which model names a call takes (gains tier names) |
| `kernel/bin/kith-pkg` | `harness_names` 679, `cmd_set_harness` 729, `cmd_set` 709 | which harnesses can be set; model on a harness change |
| `kernel/bin/kith-scratch` | `keep` (~127) | the model of a kept quick chat on another harness |

### 1b. Driver code and data (stay; they go on the guard's allow-list)

- `engines.rs` table rows, `native_claude`, `engines/tui.rs` (`tui_argv`, `codex`, `hermes`).
- `launch/plan.rs` `norm` 811 (moves to the shared reader), `claude` 1180 (builds Claude settings); `launch/exec.rs`
  `run_one` 520 and `other_engine` 615 (Claude driver or the rest); `launch/start.rs` `claude`, `launch/terminal.rs`
  `claude` (argv); `launch/assemble.rs` `claude_version`; `launch/sched_turn.rs` `build` 174 (default harness);
  `launch/settings.rs`, `launch/guard.rs`, `launch/judge.rs`, `readfence.rs`, `threads.rs`, `threads/registry.rs`,
  `steps/serve.rs` `wanted` (the `claude` flag, `.claude` folders, the claude process); `lifecycle/sweep.rs` `compact`;
  `cost/ledger.rs`, `cost/mod.rs` (Claude prices and transcripts).
- `serve/host/src/engine_run.rs` `with_network` 267, `without_apps` 307, `run` 453 (Codex network and box).
- `agent/hq.rs` `is_codex` 254, `other_engine` 260, `codex_box` 267, `launch` 1013 (wire to engine id).
- `agent/bot/hq.rs` `codex_mode`, `codex_apps_off`, `set_unbypassed_engine_mode`, `hq_params`, `owner_permit_lane`,
  `ensure_hq_session_marked` (which driver: `_meta`, Codex modes, where the ask token goes, call model).
- `agent/bot/launch.rs` `adapter`, `agent/bot/mod.rs` `instructions`, `hqmem/oneshot.rs`, `hqmem/cost.rs`.
- `agent/own_memory.rs` `switchable`, `health/procs.rs` `is_claude`, `terminal/registry.rs`, `cards/resource.rs`,
  `usage.rs` (each engine's usage reading), `api/botguests.rs` `provider_of` (an outside bot's label, not a run).
- Placeholder `backend: "claude"` on a bot row: `hub/hq.rs` `new_bot`, `api/people.rs`, `chat/group.rs`.
- `core/api/src/types.rs` `Harness` enum (contract words; it must list every table id).
- Bash and Python (the rollback copy and its helpers, not guarded): `kernel/bin/kith` (guest block 829-841, launch gate
  975, resume 928, model guards 913 and 919, engine dispatch 1621), `kith-info`, `kith-doctor`, `kith-sessions`,
  `kith-wake`, `kith-new`, `kith-init`, `kith-project`, `lib/kith-core.sh`, `lib/kith_migrate.py`, `lib/kith_bug.py`.

### 1c. Accounts and login (stay)

`core/kernel/src/accounts.rs` (`is_claude_model`, `family`, `check_entry_model`, `check_main`, `agent_harness`,
`logged_in`, `fix`, `check`, `present`, `entry_json`, `launch_env`) and `accounts/{backups,limits,listing,logins,mirror,
pick,probe,set_verbs,settings}.rs`; `plan.rs` 929 (which harness picks an account); `serve/host/src/agent/backups.rs`
`runnable` 70 (chain entries the host can run); `agent/hq.rs` `may_load` 278; `api/accounts.rs` `account_id` 169, `add`
309; `api/backups.rs` `parts` 83; `lib/kith_accounts.py`, `lib/kith_settings.py` `migrate`.

### 1d. Phases 4-5 and guests (leave)

`plan.rs` 1074 (`--resume continues Claude sessions`), `guest_gets_connectors`; `launch/guest_engine.rs` (all of it),
`launch/held.rs`; `settings/mod.rs` `guest_engines`, `guest_choice`; `lib/kith_settings.py` `GUEST_ENGINES`; the engine
column of claims, conversations and turns: `terminal/core_claims.rs` `take_as` 235 and `turn_claim` 330,
`agent/bot/writer_turn.rs` `turn_engine` 232, `core/runtime/src/{asks/ledger.rs, wake/turns.rs, wake/outside.rs,
conversations/external.rs, schedules/fire.rs, import/*, transcripts/*, authority/agent_move*.rs}`;
`followups/source.rs` 81 (see section 0 point 4: a bug, fixed with the engine column, not by these phases).

## 2. Phases 1-3

Rule for every package: a file over about 1,500 lines that it touches is split first, in a commit that only moves code.
When a move takes model-covered code to a new file, that PR adds the file to the model's `drift.sh` FILES.

### Order and waits

| Package | What | Waits for | Models to re-read |
|---|---|---|---|
| E1 | the table: split, kinds, truthful `interactive` | nothing | none |
| E2 | callers outside contested files; `set harness` from the table | E1 | threads |
| E3 | split `plan.rs`, its callers, the guard test | E1; #2151, #2161, #2169 | revoke, threads, guest-accounts |
| E4 | one check and one refusal; lowered bypass | E3; #2150, #2161, #2169 | revoke, threads, guest-accounts, rooms, team |
| E5 | model tiers | E3; E4 (same files) | revoke, threads, guest-accounts, team |
| E6 | the host's engine list | E1, E4 | none |
| E7 Mac, E8 iOS | pickers | E6 | none |

#2165 (`agent/backups.rs`) touches nothing these edit. #2153 and #2163 change the host contract, which these do not.

### Phase 1 (E1): the table says it

Files: `core/kernel/src/engines.rs` keeps the types, `find`, `detect`, `describe`, `launch_spec` and the texts; new
`engines/table.rs` (the `ENGINES` rows) and `engines/caps.rs`. `engines::` paths stay as they are.

```rust
// engines/caps.rs
pub enum RunKind { Terminal, OneShot, Chat }   // wake, schedule and ask runs are OneShot or Chat by their route
impl Engine {
    pub fn can(&self, kind: RunKind) -> bool;  // static: the table only, nothing about this computer
}
// session_modes, refuses_unbypassed, refusal, allows_granted_mcp_asks move here unchanged.
```

Static answers, by rule (a test asserts the sets):

| Kind | Yes when | No for |
|---|---|---|
| Terminal | Kith has a builder: claude (its own launch), codex and hermes (`tui_argv`) | the other 25 |
| OneShot | claude (native); else `oneshot: Acp` and (`local` set, or Kith sets its session modes) | pi, amp, vibe, antigravity (24 yes) |
| Chat | `has_acp()` | none (all 28) |

`Enforces.interactive` is removed. `describe` and `launch_spec` keep the key `interactive`, computed as
`can(Terminal)`, and `describe` adds `"kinds": {"terminal": b, "oneshot": b, "chat": b}`. Readers of `interactive`:
only those two printers. `json.rs` copies `engine`, `acp`, `role_prompt`, `registry` into the launch object, not
`interactive`; `kernel/bin/kith` and the apps never read it. So the change for pi, opencode, qwen and antigravity moves no
behaviour, and no existing test asserts it.

Facts of this computer are **not** the table's: CLI installed, registry adapter launchable, Node needed. `engines::detect`
gives installed; `serve/host/src/agent/backends.rs` `list_from` gives the other two. "Can run a chat here" is the table
and the host combined (section 4). Rows with no registry entry (omp, kiro, hermes) need the CLI installed.

Tests: `engines.rs` unit tests gain the static sets. `kith-launch-engines-check` must pass unchanged.

### Phase 2 (E2, E3): callers ask

Nothing that runs changes, except where marked **changes**.

New shared reader (`engines/caps.rs`):

```rust
pub const DEFAULT: &str = "claude";
pub fn canonical(name: &str) -> &str;       // "" and "claude-code" -> "claude"; anything else as given
pub fn is_wire_named(id: &str) -> bool;     // claude, codex: the launch object names them, no table row is attached
pub fn takes_feed_entry(id: &str) -> bool;  // codex (not per_run_mcp: that would add hermes and pi)
```

`canonical` does not rewrite `agy`: stored session ids are `agy:<id>`. The agent's own harness is read by the existing
`accounts::agent_harness(agent_md)`.

E2:

- `core_ask.rs`, `wake_clock.rs`: delete both `harness_of_agent` bodies for one function over `accounts::agent_harness`
  (it keeps returning `None` when the snapshot cannot be read); `is_claude` becomes `canonical(e) == DEFAULT`. The two
  doors keep their own rules (`engine_of` and `way_of`); merging them changes which engine runs and is phase 4's.
  Existing `wake_clock_tests` and `core_ask_tests` pass unchanged.
- `runonce.rs` `acp_command`: the guard becomes `KITH_RUN_ONCE_ACP_COMMAND unset && (claude || !can(OneShot))`, same set.
- `exec.rs` `feed_wanted`: `takes_feed_entry`. Its tests pass unchanged.
- **Changes:** `kith-pkg` `harness_names` returns the ids of `kith kernel engines --json` with a non-empty `acp`
  (plus `claude`, `agy`); the old seven are the fallback when the program does not answer. This is what lets a picker
  offer Gemini. `kith-harness-check` adds one row (`set harness gemini` accepted, `nope` still refused).

E3:

- Split `plan.rs` (1,728 lines): the "harness and login" section (about 790-1060: harness, guest switch, account, model,
  effort) moves to `launch/plan/engine_pick.rs`.
- `plan.rs` 1159 and `launch_cmd.rs` 145 use `is_wire_named`; the ACP-or-registry row test stays. `plan.rs` 1171 drops
  the redundant clause. `launch_cmd.rs` `harness_of` uses `canonical` and `agent_harness`.
- `plan.rs` 929 stays (class c).

The guard: a unit test `core/kernel/src/engines/names_test.rs`. It reads every `.rs` file under `core/*/src`,
`serve/host/src` and `serve/host/crates/*/src` (not generated `*.gen.rs` or `wire/src`), skips test files and the
trailing test module and comment lines, and counts matches of `"claude" | "claude-code" | "codex" | "hermes"` and
`Harness::(Claude|Codex)` outside `core/kernel/src/engines*`. The allow-list in the test is `(file, count, class, why)`,
built from 1b-1d. A count above or below the list fails, with the file and lines. It is a lib test of `kith-kernel`, a
workspace member of `serve/host`, so CI's `host-test` runs it on any change under `core/**` or `serve/host/**`. It reads
files through the runtime `CARGO_MANIFEST_DIR`. Bash and Python are not covered: they are the rollback copy.

### Phase 3 (E4): one check, one refusal

```rust
// engines/caps.rs
pub enum Refusal {
    NoTerminal,                      // exit 1
    NoOneShot,                       // exit 78
    NoHostLaunch,                    // exit 1; 4 under --backup
    Guest,                           // exit 3; 4 under --backup
    NeedsBypass(Why),                // exit 79
}
pub enum Why { Plain, Lowered, GlobalOnly }
pub struct Run<'a> { pub kind: RunKind, pub owner: bool, pub bypass: bool, pub why: Why,
                     pub backup: bool, pub agent: &'a str, pub person: &'a str }
pub fn check(e: &Engine, run: &Run) -> Result<(), Refusal>;
impl Refusal { pub fn text(&self, e: &Engine, run: &Run) -> String; pub fn exit(&self, run: &Run) -> i32; }
```

`check` runs inside the plan once the harness is final (after the account pick and any backup), and again where a process
is spawned; doors may pre-check. It never refuses `Terminal` for bypass (a person is there), as today. Callers:
`plan.rs` 1159 and 1171, `launch_cmd.rs`, `runonce.rs` `run`, `engine_run.rs` `run` and `interactive`, `bot/hq.rs`
`start_refusal`, `agent/hq.rs` `confine_to`. `CANNOT_HOLD` and `NOT_AVAILABLE` become re-exports of `exit`. All texts and
codes stay byte for byte (the guest texts differ per caller today; each keeps its sentence as a variant of `text`),
except the two Hermes cases below.

**The lowered mode.** `settings::build` turns an owner's bypass into `auto` when the agent reads others' text and the
owner did not type the mode, and the refusal then says "Run the agent in bypass mode" to a person whose agent is set to
bypass. Design:

- `settings::Output` gains `lowered: Why`: `Lowered` when the cap changed the wanted mode; `GlobalOnly` when the only
  bypass is the Mac-wide `permission_mode`, which command-line runs never pass on (`mode_arg` stays empty; unchanged).
- A shared `settings::app_mode(machine, caps_file, agent) -> (bool /* bypass */, Why)` is the same rule for the host
  (no terminal, nothing typed: per-agent mode, else global, then the cap).
- One-shot: `exec.rs` writes `KITH_RUN_LOWERED` (always written or removed, as `set_run_network` does; `run_vars` keeps
  it from the engine). `engine_run.rs` reads it.
- Chat: the launch object adds `bypass_lowered: true` only when set, read by the host's `Wire` struct like `run_network`.

New texts:

- `Lowered`: "{engine} can't be held to its folders unless the agent is in bypass mode, so this run was not started.
  {agent} is set to bypass, but it reads other people's text, so Kith lowered this run to auto. Run it from your own
  terminal with `kith {agent} --bypass`, or use another engine. (An agent that only works on your own files can say
  `reads_others: false` in capabilities.yaml.)"
- `GlobalOnly`: "... Bypass is set for every agent on this Mac, which a command-line run does not take over. Set it for
  this one: `kith {agent} set permission bypassPermissions`, or use another engine."

The cap is not loosened. **Found while reading, and closed here (changes):** for a non-Claude engine with no per-agent
mode, `build` prints the Mac-wide mode **without the cap** (`launch_mode`, about line 975; bash line 1586 does the same).
With a global `bypassPermissions`, a host chat of an agent that reads others' text runs Codex with full access, and
Hermes is not refused. E4 applies the cap there, with the same `owners_word` rule the Claude branch uses. A settings test
pins it. This is worth its own early PR.

Files: `launch/settings.rs` (1,823 lines: split first, the non-Claude branch and the mode rules to
`launch/settings/mode.rs`), `agent/hq.rs` (1,788: `Launch` to `agent/hq/launch.rs`), `agent/bot/hq.rs` (1,649: modes to
`bot/hq/modes.rs`), `launch/exec.rs`, `engine_run.rs`, `runonce.rs`, `launch_cmd.rs`, `launch/plan*`. Bash is not
edited. Difftest: a corpus case with a reader, a non-Claude harness and bypass differs (cap, `bypass_lowered`); record it
in `intended.json`.

Tests that change: the Hermes refusal tests in `runonce.rs`, `bot/hq.rs` and `engines.rs` call `check`; new ones for
`Lowered` and `GlobalOnly`. `grep HERMES_REFUSES_WITHOUT_BYPASS` finds reads in `engines/` and tests only.

## 3. Model tiers (E5)

Files: new `engines/tiers.rs`; `launch/plan/engine_pick.rs`, `launch/exec.rs`, `launch/assemble.rs` (`call_model`),
`launch/guest_engine.rs` (`keeps_member_model`), `settings/mod.rs` (`valid_call_model`), `lib.rs` (`engine-models` in
`MODULES` and its version-string test), `core/acp/src/run_once.rs`, `serve/host/src/main.rs` (`EnginesAction::Model`),
`engine_run.rs`, `agent/bot/hq/`, `kernel/bin/kith-pkg`, `kernel/bin/kith-scratch`, the checks named below. Unit tests:
`model_for` over every row of the tables and each precedence step; `run_once` with a refused optional model.

A neutral name each engine maps to its own model. Names and mapping were put to Kai as a non-blocking question; this is
the default. All data is in `core/kernel/src/engines/tiers.rs`; per tier the first id is the one passed, the rest are
only recognised.

| Tier | claude | codex |
|---|---|---|
| `strong` | `opus`; also `opus*`, `fable*`, `best`, `opusplan`, `claude-opus-*`, `claude-fable-*` | `gpt-6.3-astra`; `gpt-6.2-astra`, `gpt-6-astra` |
| `standard` | `sonnet`; `sonnet*`, `claude-sonnet-*` | `gpt-6.2-sol`; `gpt-6.1-sol`, `gpt-6-sol` |
| `fast` | `haiku`; `haiku*`, `claude-haiku-*` | `gpt-6-luna` |

No per-Mac override in settings.json: it would need validation in two settings implementations, and naming a concrete
model already overrides. Other engines have no mapping.

```rust
pub struct ModelChoice { pub model: String /* empty: the engine's default */, pub soft: bool, pub note: Option<String> }
pub fn model_for(engine: &str, requested: &str, own_engine: &str, own_model: &str) -> ModelChoice;
pub fn tier_of(model: &str) -> Option<Tier>;
```

Rules, in order, with `name` = `requested`, or `own_model` when `requested` is empty and `engine != own_engine`:

1. `name` empty: default, no note.
2. `name` is a tier name: the engine's model for it, soft. No mapping: default, note.
3. `name` belongs to this engine, or belongs to neither family, or `engine == own_engine` and it is the agent's own
   line: unchanged, not soft. (Claude family is `is_claude_model`; Codex family starts `gpt-`.)
4. `name` belongs to the other family (or a Claude name on any non-Claude engine): its tier's model for this engine,
   soft, note "{name} is a {Claude|Codex} model; {agent} runs {mapped} on {engine}". No tier or no mapping: default with
   today's note. A `gpt-` name on a third engine passes through, as today.

`[1m]` is ignored when looking a tier up. So every name that works today on its own engine is passed unchanged.

**Precedence** (written into `engine_pick.rs`; the last that applies wins, then `model_for` runs once, on the final
harness):

1. the agent.md `model` when `harness == own`; on another harness with nothing else named, it is `own_model` above (today
   it is not read) **changes**
2. the resumed built-in thread's model (same harness only, as today)
3. the caller's `-m` / `KITH_MODEL` (ask, schedule, bg ask, quick chat)
4. a backup entry's own `@model`
5. a guest switch: clears 1-3, then entry model, then `guest_model` setting (as today; a tier name resolves on Claude)
6. a membership model (`keeps_member_model` also accepts tier names, or `strong` would be dropped)

The two clears that happen when the harness moves under the caller (account pick, `plan.rs` 953; `--backup` of another
harness, 1003) now clear only a name with no tier, so a mappable `-m opus` survives a fallback to Codex. Effort
handling is unchanged.

**Not offered by the account.** `soft` marks a model Kith chose:

- One-shot: `exec.rs` writes `KITH_RUN_MODEL_SOFT` (always written or removed). `core/acp` `RunSpec` gains
  `model_optional`; `run_once` today fails the run when `select_model` errors, and with `model_optional` says
  "kith: {model} is not offered here; using {engine}'s default model" and goes on. A concrete name the person typed for
  this engine still fails, as today.
- Host chat (**changes**, fixes section 0 point 1): `bot/hq.rs`, after `session/new` or `session/load` on a non-Claude
  lane, selects `launch.model` with `select_model`'s call; any error is a chat notice and the default. It is always
  optional there, since today nothing is sent at all.
- Codex terminal (`-m`): a bad id shows only at the first request and Kith cannot retry it. When soft, `engine_run`
  `interactive` reads `$CODEX_HOME/models_cache.json` (`models[].slug`, seen on codex 0.169); a listed cache without the
  id drops `-m` with the note. No cache: pass it.
- Claude: the three aliases are always accepted; no fallback needed.

**Stored.** `set harness` (`kith-pkg` `cmd_set_harness`) keeps a tier name as it is, writes a known concrete model as the
new engine's id for the same tier (`opus` -> `gpt-6.3-astra` -> `opus`), and drops an unknown one with today's message.
It asks `kith kernel engines model <engine> <model> --json`, so the mapping stays in one place; a program without the
`engine-models` token means today's drop. The round trip is comparable, not exact: `fable` or a pinned `claude-opus-4-5`
comes back as `opus`. A concrete id is stored rather than a tier name because agent repos are shared between Macs and
the bash rollback would pass `strong` to the engine. `set model` still refuses a Claude model on another harness (the
message now names the tiers) and accepts a tier name. `set harness --model <Claude model>` on another harness stays
refused. `kith-scratch keep` maps the same way.

**Where a tier can be typed**

| Place | What happens |
|---|---|
| `-m`, `kith ask -m` (a `-c` conversation stores the name), `ThreadEngine::ask`, agent.md, `guest_model`, membership model, backup `@tier` | reaches `model_for` in the plan; `ThreadEngine::ask` and the name checks already accept the words |
| schedules (`sched_turn.rs` job `model`, `harness`) | stored as typed, resolved at each fire |
| call model (`set call-model`, settings `call_model`) | calls are Claude only (`call_models` is None otherwise). `valid_call_model` accepts tiers; `assemble.rs` `call_model` returns Claude's id. Python validation unchanged |
| voice provider models (`voice.rs`) | a speech API's models, not an agent's; no tiers |

Old data: agent.md `model:`/`harness:`, bot `backend`, schedule rows and `codex@gpt-5:high` keep their meaning (the last
is passed through as today). One meaning changes: a hand-written Claude model on a Codex agent now runs that tier's
Codex model, not the default.

**Difftest and bash.** `kernel/bin/kith` is not changed; `kith-pkg`, `kith-scratch` are (they are live, not rollback).
The known corpus difference is `launch-whole-owner-claude-model-on-codex` (`-H codex -m sonnet`: Rust passes
`gpt-6.2-sol`, bash none): add `intended.json` entries for its facets. Any other case CI turns red for this reason gets
the same entry, not a corpus edit. On a rollback to bash, a typed tier name reaches the engine as written and fails; say
so in the release note. Checks whose expectation changes: `kith-harness-check` (model kept as `gpt-6.2-sol`, launch
carries it, guard rows), `kith-scratch-check` ("never reaches codex" and keep `-m opus`), `kith-agent-set-check`
(`previous_model`/`model` on set harness; `--backup codex` now carries a mapped model).

## 4. Pickers (E6-E8)

Files (E6): new `serve/host/src/agent/engine_rows.rs` with its test, `api/kith_info.rs` (`kithEngines`),
`launch/settings/mode.rs` (`app_mode`, from E4). E7 and E8 files are under Apps.

**One source: the host's `kithEngines` answer.** Today it passes `kith engines --json` through. It becomes the host's own
merge of the table and `backends::list()`, in a new `serve/host/src/agent/engine_rows.rs`. Owner only, as now; no member
or bot gets it.

Params: `{ "botId": string? }` (the agent whose effective mode applies; a quick chat sends the scratch bot's id; a new
agent sends none). Answer:

```json
{"engines": [
  {"id": "claude", "name": "Claude Code", "installed": true, "acp": ["registry"], "chat": true,  "why": null},
  {"id": "hermes", "name": "Hermes",      "installed": true, "acp": ["local"],    "chat": false,
   "why": "runs only for an agent in bypass mode"}
]}
```

`chat` is false for the first reason that holds, in this order, and `why` is that sentence:

1. "not installed on this computer" (`backends` `installed` false)
2. "needs Node.js" (`node` is `missing`)
3. "no adapter for this computer" (`available` false)
4. Hermes and `app_mode(botId)` is not bypass: "runs only for an agent in bypass mode"; with `Lowered`: "set to bypass,
   but this agent reads other people's text, so the app can't run it on Hermes". No `botId`: the first sentence.

Signed out is not a reason: the chat shows its sign-in card. Order is the table's. Registry agents Kith has no table row
for are left out.

**Contract:** no change. `kithEngines` is not in `serve/contract/host/contract.json`, which types member and bot methods;
its generator requires a non-empty `who`. So no generated TS or Swift changes, and no overlap with #2153/#2163. A host
test pins the shape. `installed` and `acp` stay, so an older Mac app's `parseQuickEngines` still works.

**Apps.** One parser each. Rows with a `chat` field are offered; one with `chat: false` is shown disabled with `why`.
The agent's current engine is always shown (the existing `withCurrent`), whatever the answer. An answer without `chat`
(older host), or an error: Claude and Codex, as today. Hermes is offered disabled rather than hidden, because a person's
terminal runs it in bypass.

- Mac: `shared/engines.ts` (parser, fallback); `HqSettings.tsx` and `NewAgentSheet.tsx` use it in place of `HARNESSES`;
  `new-agent.ts` `prefillOf` keeps the bot's `backend` when the list offers it; `quick-chat.ts` `parseQuickEngines`
  reads `chat` and keeps its current installed-and-ACP rule for an older host. The model field sends no value on an engine
  change, so `set harness` maps the model.
- iOS: `KithKit/Models/BotSections.swift` `HqSetting.harnesses` and `NewAgent.swift` `engines` become the fallback of a
  small `Decodable` `EngineRow`; `HqSettingsRows.swift` and `NewAgentSheet.swift` use the host's list. iOS has no
  quick-chat engine picker.

Tests: parser cases for a new answer, an older host's and an error, in the desktop shared tests and KithKit tests.

Guests: the pickers are the owner's. A guest's run of a Codex agent still switches to Claude (`guest_engine.rs`).

## 5. Phases 4-6 (not agreed)

- **4, claims and detached turns.** A claim and `kith-stub` lock on every start (two runs resuming one Codex session
  write it today), the true engine in the claim and conversation columns, `--resume` and the session registry for other
  engines, one rule for which engine a turn runs on. Needs the architect's thread-writers model first. Wake already
  starts any engine (116e2614d).
- **5, usage, cost and account fallback.** One usage-limit signal per driver, a cost row for non-Claude chat turns (none
  today), the bg ask's account walk. Needs the architect's design of session recording.
- **6, the host drops its copies** (`Adapter`, the wire `Harness` enum, the three `set_*_mode`). Not started.

Open for Kai: should an engine with no Kith-set modes say so on every run (today it runs in the adapter's own mode,
silently)? Recommended: a note; not part of phases 1-3. Guests on Codex: decided no for now.

## Architect review

### Ruling, 2026-11-27 (condensed)

Approve with changes; a capability table plus a few drivers, not a trait per engine. Adopted: answers keyed by kind of
run; `check` inside the plan once the engine is final, on every attempt; static answer before spawn and run-time answer
after ACP `initialize`; a refusal carries its exit-code context; drivers a closed enum, pure parts in the kernel; claim
and lock on every start, with the model before phase 4; the conversation's `engine` column is routing data, not a label;
a resume never crosses engines; phase 5 designs session recording first; Rust only, `bin/kith` is the rollback target.

Departures in this revision, for the review: no `for_run` in phases 1-3 (merging the wake and ask doors' rules changes
which engine runs, against phase 2's rule, so it moves to phase 4); no `Feature`/`Support` lists or `Driver` enum yet
(no caller in 1-3 needs more than `can`, `check` and `model_for`).

### Review 2026-12-23

