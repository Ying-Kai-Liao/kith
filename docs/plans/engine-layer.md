# The engine layer: every Kith feature, whatever the harness

Status (2026-12-23): Kai said to build phases 1-3 on 2026-12-23 ("Run it for me"), with model tiers and apps that read
the engine table. Phases 4-5 are **not agreed** and need the architect's redesign. Phase 6 is not started. Nothing below
is built unless it says "exists". Reviewed by the architect on 2026-12-23 (end of this file). Code facts are at
`origin/main` `9e42b5ff5`; line numbers are hints only.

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
   model and the effort an agent, a backup entry or a quick chat names are all ignored in chats. E5a fixes it.
2. Changing an agent's harness drops its model, and `kith AGENT set harness` knows only 7 names (`kith-pkg`
   `harness_names`).
3. The apps' pickers offer a hard-coded Claude and Codex.
4. A follow-up set from a Kith agent's chat takes the bot's `backend`, which is always `claude` (`hub/hq.rs`
   `new_bot`), so a Codex agent's follow-up fires on Claude (`followups/source.rs` `app_chat`, line 81). E2 fixes it.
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
| `kernel/bin/kith-doctor` | ~212 | is the agent's harness installed |
| `serve/host/src/followups/source.rs` | `app_chat` 81, `scheduled` 119 | which engine a follow-up is pinned to |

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
  975, resume 928, model guards 913 and 919, engine dispatch 1621), `kith-info`, `kith-sessions`,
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
conversations/external.rs, schedules/fire.rs, import/*, transcripts/*, authority/agent_move*.rs}`.

## 2. Phases 1-3

Rule for every package: a file over about 1,500 lines that it touches is split first, in a commit that only moves code.
When a move takes model-covered code to a new file, that PR adds the file to the model's `drift.sh` FILES.

### Order and waits

| Package | What | Waits for | Models to re-read |
|---|---|---|---|
| E5a | chats send mode, model, effort (section 3); **built** (#2188) | this doc only | team |
| E1 | the table: split, kinds, truthful `interactive` | nothing | none |
| E2 (built) | callers outside contested files; follow-ups; `set harness` from the table | E1 | revoke, threads, follow-ups |
| E3 | split `plan.rs`, its callers, the guard test | E1; #2151, #2161, #2169, #2172 | revoke, threads, guest-accounts |
| E4 | one check and one refusal; lowered bypass | E3; the cap PR; #2150, #2161, #2169, #2172 | revoke, threads, guest-accounts, rooms, team |
| E5b | model tiers | E3, E5a; E4 (same files) | revoke, threads, guest-accounts |
| E6 | the host's engine list | E1, E4 | none |
| E7 Mac, E8 iOS | pickers | E6 | none |

E3 adds `launch/plan/engine_pick.rs` to the FILES of revoke, threads and guest-accounts; E4 adds `agent/hq/launch.rs` to
rooms. #2165 touches `agent/backups.rs` and `agent/bot/{mod,offturn,queue,turn,writer_turn}.rs`: E5a's one `mod` line
in `bot/mod.rs` is the only overlap. #2153 and #2163 change the host contract, which these do not.

The Mac-wide bypass cap ships before E4 as its own PR (worker `engine-layer-global-cap`): for a non-Claude engine with
no per-agent mode, `settings::build` prints the Mac-wide mode **without** the reads-others cap (about line 975; bash
1586), so a reader agent's Codex chat gets full access and Hermes is not refused.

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
`interactive`; `kernel/bin/kith` and the apps never read it. So the change for pi, opencode, qwen and antigravity moves
no
behaviour, and no existing test asserts it.

Facts of this computer are **not** the table's: CLI installed, registry adapter launchable, Node needed.
`engines::detect`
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

`canonical` does not rewrite `agy`: stored session ids are `agy:<id>`. It is case-sensitive, as `norm` is; the two
doors lower-case first, so neither changes. The agent's own harness is read by the existing
`accounts::agent_harness(agent_md)`.

E2 (built; `is_wire_named` waits for its first caller in E3):

- `core_ask.rs`, `wake_clock.rs`: delete both `harness_of_agent` bodies for one function over `accounts::agent_harness`
  (it keeps returning `None` when the snapshot cannot be read); `is_claude` becomes `canonical(e) == DEFAULT`. The two
  doors keep their own rules (`engine_of` and `way_of`, section 5); each gets a table test that pins its rows.
  Existing `wake_clock_tests` and `core_ask_tests` pass unchanged.
- `runonce.rs` `acp_command`: the guard becomes `KITH_RUN_ONCE_ACP_COMMAND unset && (claude || !can(OneShot))`, same
  set.
- `exec.rs` `feed_wanted`: `takes_feed_entry`. Its tests pass unchanged.
- **Changes:** `kith-pkg` `harness_names` returns the ids of `kith kernel engines --json` with a non-empty `acp`
  (plus `claude`, `agy`); the old seven are the fallback when the program does not answer. This is what lets a picker
  offer Gemini. `kith-harness-check` adds one row (`set harness gemini` accepted, `nope` still refused).
  `kith-doctor` asks the same command's `installed` instead of looking for a program named after the harness, which
  would call many of these missing.
- **Changes:** follow-ups. `app_chat` pins nothing for a Kith agent's chat, so the job runs as the agent does. For a
  quick chat (the built-in bot) it pins the thread's `ThreadEngine` only when that engine has a one-shot, and otherwise
  `followups/create.rs` refuses with "{engine} can't run a follow-up: it only chats". `scheduled` passes on no pin from
  a `fu-` job that says `claude` while the agent's harness does not (what the old rule wrote).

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
    NeedsBypass(Why),                // exit 79
}
pub enum Why { Plain, Lowered, LoweredGlobal, GlobalOnly }
pub struct Run<'a> { pub kind: RunKind, pub bypass: bool, pub why: Why, pub backup: bool, pub agent: &'a str }
pub fn check(e: &Engine, run: &Run) -> Result<(), Refusal>;
impl Refusal { pub fn text(&self, e: &Engine, run: &Run) -> String; pub fn exit(&self, run: &Run) -> i32; }
```

Where `check` runs, once the harness is final (after the account pick and any backup):

- One-shots: inside the plan, and again where the process is spawned.
- Chats: **never `NeedsBypass` in the plan** when it prints `--launch-json`. The host turns a failed launch into "failed
  (exit 79)" and loses the sentence, and tidying and summaries of a Hermes agent would start failing. `bot/hq.rs`
  `start_refusal` calls `check` on the launch object.
- Never for `Terminal` and bypass (a person is there), as today.

Callers: `plan.rs` 1159, `launch_cmd.rs`, `runonce.rs` `run`, `engine_run.rs` `run` and `interactive`, `bot/hq.rs`
`start_refusal`. The guest refusals (`plan.rs` 1171, `agent/hq.rs` `confine_to`) and their texts stay where they are:
the host's is its own independent check. `CANNOT_HOLD` and `NOT_AVAILABLE` become re-exports of `exit`. All texts and
codes stay byte for byte, except the Hermes cases below.

**The lowered mode.** `settings::build` turns an owner's bypass into `auto` when the agent reads others' text and the
owner did not type the mode, and the refusal then says "Run the agent in bypass mode" to a person whose agent is set to
bypass. Design:

- `settings::Output` gains `lowered: Why`. For a reader agent the cap decides first: `Lowered` (the agent's own setting
  was bypass) or `LoweredGlobal` (the Mac-wide one was). Only for an agent that is not a reader can it be `GlobalOnly`:
  the only bypass is Mac-wide, which command-line runs never pass on (`mode_arg` stays empty; unchanged). This order
  matters: telling a reader to "set permission bypassPermissions" would lead straight to the next refusal.
- `settings::app_mode(machine, caps_file, agent) -> (bool /* bypass */, Why)` is the same rule for the host (no
  terminal, nothing typed). It reuses the cap PR's rule; there is one copy.
- One-shot: `exec.rs` writes `KITH_RUN_LOWERED` (always written or removed, as `set_run_network` does; `run_vars` keeps
  it from the engine). `engine_run.rs` reads it.
- Chat: the launch object adds `bypass_lowered`, only when set, read by the host's `Wire` struct like `run_network`.

New texts, all starting "{engine} can't be held to its folders unless the agent is in bypass mode, so this run was not
started.":

- `Lowered`: "{agent} is set to bypass, but it reads other people's text, so Kith lowered this run to auto. Run it from
  your own terminal with `kith {agent} --bypass`, or use another engine. (An agent that only works on your own files can
  say `reads_others: false` in capabilities.yaml.)"
- `LoweredGlobal`: the same, but opening "Bypass is set for every agent on this Mac, but {agent} reads other people's
  text".
- `GlobalOnly`: "Bypass is set for every agent on this Mac, which a command-line run does not take over. Set it for this
  one: `kith {agent} set permission bypassPermissions`, or use another engine."

The cap is not loosened.

Files: `launch/settings.rs` (1,823 lines: split first, the non-Claude branch and the mode rules to
`launch/settings/mode.rs`), `agent/hq.rs` (1,788: `Launch` to `agent/hq/launch.rs`), `agent/bot/hq.rs` (1,649: modes to
`bot/hq/modes.rs`), `launch/exec.rs`, `engine_run.rs`, `runonce.rs`, `launch_cmd.rs`, `launch/plan*`. Bash is not
edited. A difftest case that differs by `bypass_lowered` is recorded in `intended.json`.

Tests that change: the Hermes refusal tests in `runonce.rs`, `bot/hq.rs` and `engines.rs` call `check`; new ones for the
three new `Why`s. `grep HERMES_REFUSES_WITHOUT_BYPASS` finds reads in `engines/` and tests only.

## 3. Models (E5a, E5b)

### E5a: every non-Claude chat selects mode, model, effort (no tiers needed)

**Built** (#2188). On codex-acp 2.16.1 all three take effect after `session/new` and after `session/load`.

The launch object already carries all three; the host applies only some of the modes and neither of the others.

**First step:** try on a real codex-acp session whether a mode and a model set after `session/load` take effect. Nobody
has. If they do not, stop and report.

- New file `serve/host/src/agent/bot/session_setup.rs`, one function called after both `session/new` and `session/load`:
  it holds the existing per-engine mode dispatch, then selects the model, then the effort. `bot/hq.rs` changes only at
  those two branches (about 1040-1060 and 1100-1125), `bot/mod.rs` by one `mod` line. #2150 and #2172 have `bot/hq.rs`
  open; their hunks are near `background_env` (150) and the folder and `hq::launch` calls (700-775), not these branches.
- **Mode on load:** today the load branch sets none for an unboxed Codex session, though `session/new` does. Fixed here.
- **Model:** `bot/launch.rs` `select_model` with `launch.model`, on every load. **Effort:** taken from the options the
  model change returned (`core/acp` `run_once` reads the old ones: fix that too). One `effort_for(effort, listed)` in
  the
  kernel serves chats and one-shots: a listed value as it is; `max` not listed becomes `xhigh`. The terminal is
  unchanged (`tui.rs`).
- **Errors:** a timeout stays an error (`timed_request` has killed the process). Any other refusal is a chat notice and
  the adapter's default.
- **Warm owner session:** it returns before any launch, so a changed model or effort waits for the next process start,
  as on Claude today. A person's turn already relaunches. Relaunching idle chats from `kithSetSetting` is a later
  change.
- **No model named:** a resumed session keeps the model it had; `set model default` takes effect in a new session.

Tests: a fake ACP agent records the calls and their order after new and load, including the unboxed Codex mode on load,
a refused model, a timeout, and a `codex@gpt-5:high` backup entry (chats ignore that model today).

### E5b: tiers

A neutral name each engine maps to its own model. Three tiers, and a Claude name always maps with a note: **default, Kai
can change it** (the flow inbox's standing answer accepted it; that is not Kai's own word). All data is in
`core/kernel/src/engines/tiers.rs`; per tier the first id is the one passed, the rest are only recognised.

| Tier | claude | codex (family) |
|---|---|---|
| `strong` | `opus`; also `opus*`, `fable*`, `best`, `opusplan`, `claude-opus-*`, `claude-fable-*` | `gpt-6.3-astra`; `gpt-*-astra` |
| `standard` | `sonnet`; `sonnet*`, `claude-sonnet-*` | `gpt-6.2-sol`; `gpt-*-sol`, `gpt-*-terra` |
| `fast` | `haiku`; `haiku*`, `claude-haiku-*` | `gpt-6-luna`; `gpt-*-luna` |

No per-Mac override in settings.json: it would need validation in two settings implementations, and naming a concrete
model already overrides. Other engines have no mapping.

```rust
pub struct ModelChoice { pub model: String /* empty: the engine's default */, pub soft: bool, pub note: Option<String> }
pub fn model_for(engine: &str, requested: &str, own_model: &str) -> ModelChoice;
pub fn tier_of(model: &str) -> Option<Tier>;
```

Rules, in order, with `name` = `requested`, else `own_model` (agent.md's):

1. `name` empty: default, no note.
2. `name` is a tier name: the engine's model for it, soft. No mapping: default, note.
3. `name` belongs to this engine's family, or to neither: unchanged, not soft. (Claude family is `is_claude_model`;
   Codex family starts `gpt-`.)
4. `name` belongs to the other family (a Claude name on any non-Claude engine): its tier's model for this engine, soft.
   The note ("{name} is a Claude model; this run uses {mapped}") is for a name asked for this run (`-m`, a backup
   entry);
   a stored agent.md name does not repeat it. No tier or no mapping: default with today's note. A `gpt-` name on a third
   engine passes through, as today.

`[1m]` is ignored when looking a tier up. So every name that works today on its own engine is passed unchanged.

**Precedence** (in `engine_pick.rs`; the last that applies wins, then `model_for` runs once, on the final harness):

1. the agent.md `model`, on whatever harness is final: the fallback to another engine maps it (today it is not read)
   **changes**
2. the resumed built-in thread's model (same harness only, as today)
3. the caller's `-m` / `KITH_MODEL` (ask, schedule, bg ask, quick chat)
4. a backup entry's own `@model`
5. a guest switch: clears 1-3, then entry model, then `guest_model` setting (as today; a tier name resolves on Claude)
6. a membership model (`keeps_member_model` also accepts tier names, or `strong` would be dropped)

The two clears that happen when the harness moves under the caller (account pick, `plan.rs` 953; `--backup` of another
harness, 1003) now clear only a name with no tier, so a mappable `-m opus` survives a fallback to Codex.

**Stored: agent.md keeps what the person wrote.** Moving off Claude, `set harness` (`kith-pkg` `cmd_set_harness`) keeps
a
Claude name (and a tier name); it maps at each launch, so moving back is exact and it follows the table. Moving to
Claude, a Codex name with a tier is written as the alias (`opus`, `sonnet`, `haiku`), one without is dropped, as today.
Between two other engines the Claude or tier name stays and any other is dropped. `set model` (`cmd_set_field`) and
`set harness --model` accept a Claude name on any harness, and print what will run, asked of
`kith kernel engines model <engine> <model> --json` (a new verb, so the mapping stays in one place; a program without
the
`engine-models` token means today's rules). `kith-scratch keep` passes a Claude name through. `kith-info` adds
`model_runs` when it differs from `model`, and the apps' settings show it.

**Not offered by the account.** `soft` marks a model Kith chose:

- One-shot: `exec.rs` writes `KITH_RUN_MODEL_SOFT` (always written or removed). `core/acp` `RunSpec` gains
  `model_optional`; `run_once` today fails the run when `select_model` errors, and with `model_optional` says
  "kith: {model} is not offered here; using {engine}'s default model" and goes on. A concrete name typed for this engine
  still fails, as today. The cost row (`engine_run.rs`) records the model that ran, not the one asked for.
- Chats: E5a already falls back with a notice.
- Codex terminal (`-m`): a bad id shows only at the first request (tried once with `codex exec` 0.169.0 on a ChatGPT
  login: it starts, then exits 1, "model is not supported"; the interactive terminal was not tried). Only for a soft
  model, inside the Codex driver code of `engine_run` `interactive`, read `models_cache.json` (`models[].slug`) of the
  launch's own `CODEX_HOME`; drop `-m` with the note when a non-empty list lacks the id. Missing, unreadable or empty:
  pass `-m`.
- Claude: the three aliases are always accepted; no fallback needed.

**Where a tier can be typed**

| Place | What happens |
|---|---|
| `-m`, `kith ask -m` (a `-c` conversation stores the name), `ThreadEngine::ask`, agent.md, `guest_model`, membership model, backup `@tier` | reaches `model_for` in the plan; `ThreadEngine::ask` and the name checks already accept the words |
| schedules (`sched_turn.rs` job `model`, `harness`) | stored as typed, resolved at each fire |
| call model (`set call-model`, settings `call_model`) | calls are Claude only (`call_models` is None otherwise). `valid_call_model` accepts tiers; `assemble.rs` `call_model` returns Claude's id. Python validation unchanged |
| voice provider models (`voice.rs`) | a speech API's models, not an agent's; no tiers |

Old data: agent.md `model:`/`harness:`, bot `backend`, schedule rows and `codex@gpt-5:high` keep their meaning. One
meaning changes: a Claude model on a Codex agent now runs that tier's Codex model, not the default.

Files: new `engines/tiers.rs`; `launch/plan/engine_pick.rs`, `launch/exec.rs`, `launch/assemble.rs` (`call_model`),
`launch/guest_engine.rs` (`keeps_member_model`), `settings/mod.rs` (`valid_call_model`), `lib.rs` (`engine-models` in
`MODULES` and its version-string test), `core/acp/src/run_once.rs`, `serve/host/src/main.rs` (`EnginesAction::Model`),
`engine_run.rs`, `kernel/bin/{kith-pkg, kith-scratch, kith-info}`. Unit tests: `model_for` over every row and each
precedence step; `run_once` with a refused optional model.

**Difftest and bash.** `kernel/bin/kith` is not changed (it drops a Claude name on Codex, so a rollback is safe for
stored names; a typed tier name fails there: say so in the release note). The known corpus difference is
`launch-whole-owner-claude-model-on-codex` (`-H codex -m sonnet`: Rust passes `gpt-6.2-sol`, bash none): add
`intended.json` entries for its facets, and the same for any other case CI turns red for this reason. Checks whose
expectation changes: `kith-harness-check` (a Claude model stays stored on Codex, the launch carries `gpt-6.2-sol`,
`set model` accepts it), `kith-scratch-check` (keep writes `-m opus`; codex still never gets it),
`kith-agent-set-check` (`previous_model`/`model` on set harness and `set model`).

## 4. Pickers (E6-E8)

Files (E6): new `serve/host/src/agent/engine_rows.rs` with its test, `api/kith_info.rs` (`kithEngines`),
`launch/settings/mode.rs` (`app_mode`, from E4). E7 and E8 files are under Apps.

**One source: the host's `kithEngines` answer.** Today it passes `kith engines --json` through. It becomes the host's
own
merge of the table and `backends::list()`, in a new `serve/host/src/agent/engine_rows.rs`. Owner only, as now; no member
or bot gets it.

Params: `{ "botId": string? }` (the agent whose effective mode applies; a quick chat sends the scratch bot's id; a new
agent sends none). Answer:

```json
{"engines": [
  {"id": "antigravity", "aliases": ["agy"], "name": "Antigravity", "installed": true, "acp": ["registry"],
   "chat": true, "why": null, "oneshot": false, "sets_mode": false,
   "note": "chat only: no schedules, wakes or asks. Kith can't set its permission mode",
   "settings_why": "reads other people's text, and Kith can't set this engine's permission mode"}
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

Each row also says what the engine can't do:

- `oneshot` = `can(OneShot)`. False (pi, amp, vibe, antigravity): its schedules, wakes and asks exit 78.
- `sets_mode`: Kith sets its permission mode (claude, and rows with `session_modes`). False: it runs in the adapter's
  own mode, whatever the app shows.
- `note`: the sentences for those two, or null.
- `settings_why`: set when `sets_mode` is false and the agent reads others' text (the kernel's `reads_others`, true when
  the line is missing; no `botId` counts as true). The agent's settings and new-agent pickers then show the row
  disabled with it. The quick-chat picker ignores it: it offers what it offers today, with `note`.

Whether such engines are offered at all is **with Kai as a question**; the two rules above are the default. There is no
new run-time refusal.

**Contract:** no change. `kithEngines` is not in `serve/contract/host/contract.json`, which types member and bot
methods;
its generator requires a non-empty `who`. So no generated TS or Swift changes, and no overlap with #2153/#2163. A host
test pins the shape. `installed` and `acp` stay, so an older Mac app's `parseQuickEngines` still works.

**Apps.** One parser each. Rows with a `chat` field are offered; one with `chat: false` is shown disabled with `why`;
`note` shows under an offered row. `agy` and `antigravity` are one engine (`aliases`), so a current engine never shows
twice.
The agent's current engine is always shown (the existing `withCurrent`), whatever the answer. An answer without `chat`
(older host), or an error: Claude and Codex, as today. Hermes is offered disabled rather than hidden, because a person's
terminal runs it in bypass.

- Mac: `shared/engines.ts` (parser, fallback); `HqSettings.tsx` and `NewAgentSheet.tsx` use it in place of `HARNESSES`;
  `new-agent.ts` `prefillOf` keeps the bot's `backend` when the list offers it; `quick-chat.ts` `parseQuickEngines`
  reads `chat` and keeps its current installed-and-ACP rule for an older host. The model field sends no value on an
  engine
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
  starts any engine (116e2614d). Its input is today's two rules, which answer different questions:

  | | `core_ask.rs` `engine_of` (starts a run) | `wake_clock.rs` `way_of` (continues a session) |
  |---|---|---|
  | first | the turn's `engine`, if not Claude | a session id with no prefix is Claude's |
  | then | the agent's harness | the agent's harness, else the turn's `engine`: Claude resumes as Claude; the same as the prefix launches; another is refused |
  | last | the turn's `engine` (unreadable file) | |

  The engine column is not true yet either: `schedules/fire.rs` (about 405) and `sched_turn.rs` (about 174) label a job
  with no harness `claude`, the same as a job pinned to Claude.

  Still true before `RUNS_WAKE_TURNS` may be turned on: the core records a request refused under a claim (the session
  would run wider than the agent's mode) as answered though it never ran. The host shows its waiting message as not sent.
- **5, usage, cost and account fallback.** One usage-limit signal per driver, a cost row for non-Claude chat turns (none
  today), the bg ask's account walk. Needs the architect's design of session recording.
- **6, the host drops its copies** (`Adapter`, the wire `Harness` enum, the three `set_*_mode`). Not started.

Open for Kai: whether an engine Kith sets no mode for is offered (section 4). Guests on Codex: decided no for now.

## Architect review

### Ruling, 2026-11-27 (condensed)

Approve with changes; a capability table plus a few drivers, not a trait per engine. Adopted: answers keyed by kind of
run; `check` inside the plan once the engine is final (since narrowed for chats, phase 3), on every attempt; static
answer before spawn and run-time answer after ACP `initialize`; a refusal carries its exit-code context; drivers a
closed
enum, pure parts in the kernel; claim and lock on every start, with the model before phase 4; the conversation's
`engine`
column is routing data, not a label; a resume never crosses engines; phase 5 designs session recording first; Rust only,
`bin/kith` is the rollback target.

### Review 2026-12-23

Approve with changes. Accepted as written: `for_run` waits for phase 4; no `Feature` lists or `Driver` enum yet; the
kinds table; the file splits.

| # | Ruling | Where |
|---|---|---|
| 1 | keep the Claude name in agent.md; map at launch; alias only moving to Claude | 3, E5b |
| 2 | one selector after new and load; timeout stays an error; load sets Codex's mode | 3, E5a |
| 3 | the plan never refuses bypass for `--launch-json` | phase 3 |
| 4 | the cap wins over "Mac-wide only"; Mac-wide reader gets its own sentence; one rule | phase 3 |
| 5 | rows say chat-only and no-mode-set; offering them is with Kai | 4 |
| 6 | models column and FILES additions | order table |
| 7 | E3, E4 wait for #2172; #2165 line corrected | order table |
| 8 | follow-up fix in E2 | phase 2 |
| 9 | cache read only for a soft model, own `CODEX_HOME`, pass `-m` on any doubt | 3, E5b |
| 10 | split E5; chat fix first | order table, 3 |
| 11 | guest check and texts stay out of E4 | phase 3 |
| 12 | Codex tiers by family; terra is standard | 3, E5b |
| 13 | cost row records the model that ran; one effort mapping | 3 |
| 14 | both doors' rules written and pinned | phase 2, 5 |
| 15 | `agy` is `antigravity` | 4 |
| 16 | test backup entries with a model in chats | 3, E5a |
| 17 | case rule unchanged and stated | phase 2 |
| 18 | `kith-doctor` uses the table | phase 2 |
