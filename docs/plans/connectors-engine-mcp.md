# Connectors per engine: how each engine takes MCP servers (B4)

Read at origin/main c1b76af3c (2026-11-30). Answers gap G9 of the connectors plan (architect, 2026-11-30). Pinned by
`launch/mcp.rs` tests and `engines/tui/tests.rs` (`codex_gets_each_granted_connector...`, `hermes_takes_no_connectors...`).

A connector is a mirrored service file whose `mcp` is `kith serve mcp local|remote --connector <id>` (serve/host/src/market/mirror.rs:44-49).
`kith-auth mcp-config` (core/kernel/src/secrets/mcp.rs:122-168) turns each granted one into a **stdio** server:
`{command: <kith program>, args: ["kernel","secrets","exec","--for",A,ID,"--", <kernel>/bin/kith,"serve","mcp",KIND,"--connector",ID], env: {...}}`
(a bare `kith` becomes the kernel's own `bin/kith`, mcp.rs:103-114). So to every engine a connector, local or remote, is a stdio
command. A `url` entry exists only for a package's own `mcp.json`.

## 1. Terminal and one-shot launch

The owner's merged config (granted services, then the package's `mcp.json`; `launch/mcp.rs:34-71`, `plan.rs:1279-1320`) is `{"mcpServers": {...}}`.

| Engine | How it reaches the engine |
|---|---|
| claude | `--mcp-config <json or file>`; `--strict-mcp-config` unless the owner's own terminal (`launch/args.rs:38-49`). Inline for a launch, a file `runs/<pid>.mcp.json` for a run here (`exec.rs:492-497`). The package `mcp.json` is a second `--mcp-config` (args.rs:51-56). `kithpermit` is a third (`start.rs:146-153`, only when the run holds a token pair). |
| codex | terminal: `-c mcp_servers.<name>=<toml inline table>` per server (`engines/tui.rs:101-125`), reached through `kith kernel engine-run codex --interactive` (`kernel/bin/kith:1556-1560`, `serve/host/src/engine_run.rs:243-250`). Name is bare when `[A-Za-z0-9_-]+`, else a quoted TOML key (tui.rs:114-120). `default_tools_approval_mode = "approve"` is added, empty `env` left out. One-shot: ACP, below. |
| hermes | terminal: **none**. `hermes chat` gets no server; the run prints "hermes takes no MCP servers per run; this run is without a, b" (tui.rs:148-155). To change it: write servers into Hermes's own config (`~/.hermes/config.yaml`, which Kith leaves alone today) or run the terminal over `hermes acp`; neither exists. One-shot: ACP, below. |

`KITH_RUN_MCP` (the files `engine-run` merges, `engine_run.rs:157-169`) holds the granted file and the package `mcp.json` only. **`kithpermit` is not in it**:
codex and hermes runs never have the permit server. Only claude does (`start.rs`). Guest runs on any non-claude engine are refused at launch (`kernel/bin/kith:928`, `serves_guests`).

## 2. Host and ACP path

The host runs `kith <agent> --launch-json` and reads `mcp_servers` (an object map, the same merge as above, plus the host's `kith-files` server added at `agent/bot/hq.rs:519`).

- **claude** (`agent/hq.rs:1114-1165`): servers go in `_meta.claudeCode.options.mcpServers` (the map as is) with `strictMcpConfig`. ACP `mcpServers` is `[]` on purpose (hq.rs:1209).
- **every other engine, codex included: the host already sends ACP `mcpServers`.** `hq_params` (`serve/host/src/agent/bot/hq.rs:350-380`) builds the list for `session/new`
  and, with `sessionId`, `session/load`. So G9 as written ("ACP `mcpServers` is always `[]`") is true only of the Claude branch. Connectors, being stdio, already go through.
- one-shot over ACP (`engine_run.rs:333`, `runonce.rs:128`): `kith_acp::mcp_servers` (`core/acp/src/run_once.rs:173-196`), put in `session/new` (run_once.rs:262).

Conversion, object map to ACP list (ACP spec: stdio `{name, command, args, env:[{name,value}]}`; remote `{type:"http"|"sse", name, url, headers:[{name,value}]}`):

| input | `kith_acp::mcp_servers` (correct) | `hq_params` (host chat, bot/hq.rs:352-361) |
|---|---|---|
| stdio `{command,args,env:{K:V}}` | `{name,command,args,env:[{name:K,value:V}]}`, missing args -> `[]`, non-string env value -> `""` | same, but a missing `args` is `null` and a non-string value is passed raw |
| `{url, headers:{K:V}}` | `{type:"http",name,url,headers:[{name,value}]}` | **wrong**: emitted as a stdio entry with `command: null` (no `url`, no `type`) |
| `sse` | not produced (only `http`) | not produced |

F11 should have `hq_params` call `kith_acp::mcp_servers(&json!({"mcpServers": launch.mcp_servers}))` instead of its own loop (the host crate already depends on `kith-acp`). That fixes the url case
and the null `args`. For connectors nothing changes, since they are stdio. The ACP session also needs the adapter to honour the list (below). Ordering and `session/load`: the same list goes in both.

Which adapters honour `mcpServers`: from the repo alone, **not confirmed** for any. What the repo says: the engine table marks codex and hermes `per_run_mcp: true` (`core/kernel/src/engines.rs:448`, `:955`), with the comment
"`hermes acp` ... per-session MCP servers" (engines.rs:941), and `allows_granted_mcp_asks` (engines.rs:173-176) says codex-acp names the granted server in its tool ask, which implies codex-acp loads the servers it is given.
The adapters' code (codex-acp from the ACP registry, `hermes acp`) is not in this repo; no test here runs one. `kith-acp` (`kernel/bin/kith-acp`) is the other direction: it is an ACP *server* for outside clients and
**drops** every client `mcpServers` entry not named in `--keep` (kith-acp:104-110), so a connector never goes through it.
Host adapter commands: hermes = the CLI's `hermes acp` (`local`, engines.rs:947); codex = the registry's `codex-acp` (`registry: Some("codex-acp")`, started by `launch_candidates`, `agent/backends.rs:316-336`).

## 3. Owner only (I2)

Every path holds. `mcp_config`'s `wanted()` adds connect-granted services only when `is_owner` (secrets/mcp.rs:47-66; test `a_granted_but_not_needed_service_reaches_the_owner_only`). The launch is stricter:
it calls `mcp_config` only when `p_owner` (plan.rs:1281) and `merged` returns the permit server alone for anyone else (launch/mcp.rs:43-45; new test). The bash path computes the config for everyone
(`kernel/bin/kith:1427`) but `merged_mcp` drops it for a guest (:1451). Host chat and one-shot read the same `mcp_servers` / `KITH_RUN_MCP`, so a guest gets `kithpermit` only, on claude.

## 4. Release: a gap

Tarball and formula ship what is needed except the verb itself:

- Shipped: `bin/kith` (the Rust binary, which contains `serve mcp local|remote`, `serve/host/src/main.rs:1956-1957`), `bin/kith-stub`, `bin/kith-holder`, and `share/kith/kernel` incl. `bin/kith`, `bin/kith-serve`, `bin/kith-auth`
  (`scripts/package-release.sh` runs `stage-kernel.sh`; `packaging/homebrew/kith.rb` installs `bin/*` and all of `share/kith`). Nothing else is exec'd: `serve_local` spawns the connector's own command with `shell::program`
  (serve/host/src/mcp.rs:415), searching the host's PATH list (`agent/backends.rs:161`), which finds npx/uvx/docker only if the *proxy's* PATH has them. That PATH is the engine's, not the host's (a launchd host's PATH is separate).
  Not verified, but it is where "Install its runtime" errors (G8) come from.
- **Gap: nothing routes `kith serve mcp ...` to the binary.** The service file runs `<kernel>/bin/kith serve mcp ...`; `bin/kith:254` execs `bin/kith-serve "$@"`, whose verb list
  (`kernel/bin/kith-serve:244-272`: start, stop, restart, home-guard, status, relay, cloud, link, unlink, sample-cards, endpoint, help) has no `mcp`, and ends in `unknown command 'mcp'` (exit 2).
  The binary's `Sub::Mcp` (main.rs:1955-1957) is reached only as `kith mcp ...` or `kith-serve mcp ...`. By reading; not run (no local `kith serve`).
  Fix, one line in kernel/bin/kith-serve before `help|-h|--help)`: `mcp) shift; [ -x "$BIN" ] || { echo "kith serve: not installed" >&2; exit 1; }; exec "$BIN" mcp "$@" ;;`
  (no `home_guard`: the proxy only talks to the running host over loopback). Add a case to `kernel/tests/kith-grants-check` that `kith-serve mcp local --connector x` does not say "unknown command".
  Until then every connector start fails for every engine, claude included. Owner: whoever owns kernel/bin (not this PR: confirm-and-pin only).
- Windows has no `kith-serve` script (the host is the router; W11), not checked here.

## What F11 needs, in short

1. Connectors already reach codex/hermes chat over ACP as stdio entries; the work is (a) use `kith_acp::mcp_servers` so url servers are right, (b) fix the `serve mcp` routing above, (c) confirm on a real `hermes acp` and `codex-acp` that `session/new` `mcpServers` is honoured.
2. Hermes terminal sessions stay without connectors until someone writes its config or moves the terminal to ACP.
3. codex/hermes never get `kithpermit` (owner runs only, so no guest path is affected).

## If plan §7 option B lands

Option B makes the mirror's `mcp` the real command with `${VAR}` args, with secrets injected by `kith-auth exec`. Per engine nothing changes in kind:
every engine still gets a stdio command (or an ACP stdio entry) built from the merge, so the tests above and the F11 conversion stay the same, only the
`command`/`args` values differ. The `kith serve mcp` routing gap (section 4) goes away if the command no longer goes through `bin/kith-serve`. Two things to recheck then:
`${VAR}` must be expanded before the engine sees it (codex `-c` and ACP entries do no expansion), and the PATH question for npx/uvx/docker stays open.
