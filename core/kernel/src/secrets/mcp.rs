//! `kith-auth mcp-config AGENT` in process (retire-python P1-15, design 2026-11-21-mcp-exec 2.2): the `--mcp-config` servers of
//! the shared services an agent is granted. It prints byte for byte what the Python printed except for how a server starts:
//! through this program (`<kith> kernel secrets exec --for A SVC -- CMD...`), or, for a program that does not list the
//! module `secrets-exec` (or with `KITH_SECRETS_EXEC=python`), through `<kernel>/bin/kith-auth exec ...` as before.
//!
//! Secrets are resolved when the server starts, inside `exec`, so they never land in a config file or in the agent's own
//! environment. Here they are only looked up once to leave out a server whose secrets don't resolve.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::authority::Authority;
use super::session::{Env, Session};
use super::{Ctx, Die, R, arr, canonical, die, get, is_owner, parent_of, pyjson, truthy};
use crate::hostlocal::which::HOST_VARS;
use crate::launch::room::is_room_person;

/// How a server's start is written into the config (decided once per launch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Starter {
    /// `<kernel>/bin/kith-auth exec ...`: the script, the rollback and what a program without `secrets-exec` gets.
    Script,
    /// `<program> kernel secrets exec ...`.
    Program(String),
}

/// The program that starts the servers: `kith_bin` when it lists `secrets-exec` and `KITH_SECRETS_EXEC` is not `python`
/// (the rollback, deleted with the script). `lists` asks a program for its modules.
pub fn exec_program(
    kith_bin: Option<&str>,
    secrets_exec: Option<&str>,
    lists: impl Fn(&Path) -> bool,
) -> Starter {
    match kith_bin
        .filter(|b| !b.is_empty() && secrets_exec != Some("python") && lists(Path::new(b)))
    {
        Some(bin) => Starter::Program(bin.to_owned()),
        None => Starter::Script,
    }
}

/// What `mcp-config` made: the config and the lines it said on stderr (a server it left out, and why).
#[derive(Debug)]
pub struct McpConfig {
    pub config: Value,
    pub notes: Vec<String>,
}

/// `mcp_wanted`: `[(service, declared)]`, what a run may start as MCP servers. The owner's run: the package's `needs:`
/// (declared), then whatever else the agent's own row grants (connected with `kith <agent> connect`). A guest's run
/// (guest-own-connectors I2): the connectors in the row of that guest (`<agent>@<person>`), plus a `needs:` service only
/// when that row holds it; never the agent's own row. A room person, a bot and a run with no person get none.
fn wanted(s: &Session<'_>, agent: &str) -> R<Vec<(String, bool)>> {
    let who = s.acting();
    if !is_owner(s.auth, &who) {
        if is_room_person(&who) || parent_of(s.auth, &who).is_some() {
            return Ok(vec![]);
        }
        // the owner's switch for this share (`members[agent][person].own_accounts`; absent or null is off): with it off no guest
        // connector starts even if a row is left (the core deletes them, this does not rely on that alone, G5)
        if !truthy(get(
            get(get(get(s.auth, "members"), agent), &canonical(s.auth, &who)),
            "own_accounts",
        )) {
            return Ok(vec![]);
        }
        let key = format!("{agent}@{}", canonical(s.auth, &who));
        let needs = s.needs(agent);
        let mut out = Vec::new();
        if let Value::Object(row) = get(get(s.auth, "grants"), &key) {
            let mut names: Vec<&String> = row.keys().filter(|n| service_name(n)).collect();
            names.sort();
            for n in names {
                if needs.contains(n) || s.connector(n, agent)? {
                    out.push((n.clone(), false));
                }
            }
        }
        return Ok(out);
    }
    let needs = s.needs(agent);
    let mut out: Vec<(String, bool)> = needs.iter().map(|n| (n.clone(), true)).collect();
    if let Value::Object(row) = get(get(s.auth, "grants"), agent) {
        let mut names: Vec<&String> = row.keys().collect();
        names.sort();
        out.extend(
            names
                .into_iter()
                .filter(|n| !needs.contains(n) && service_name(n))
                .map(|n| (n.clone(), false)),
        );
    }
    Ok(out)
}

/// `SERVICE_RE`: `^[a-z0-9][a-z0-9._-]{0,39}$`.
fn service_name(n: &str) -> bool {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    n.chars().next().is_some_and(ok)
        && n.len() <= 40
        && n.chars().all(|c| ok(c) || matches!(c, '.' | '_' | '-'))
}

/// `mcp_spec`: the service's spec when it is an MCP server, else `None`. A declared service with no file is a refusal as
/// ever; a granted one whose file is gone (a connector the host removed) is skipped with a note, never a failure.
fn mcp_spec(
    s: &Session<'_>,
    agent: &str,
    svc: &str,
    declared: bool,
    notes: &mut Vec<String>,
) -> R<Option<Value>> {
    let spec = if declared {
        Some(s.service(svc, Some(agent))?)
    } else {
        let spec = s
            .service_file(svc, Some(agent))
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if spec.is_none() {
            notes.push(format!(
                "kith: {agent}: {svc} is granted but its service file is gone; skipped (kith {agent} connectors)"
            ));
        }
        spec
    };
    Ok(spec.filter(|sp| get(sp, "kind").as_str() == Some("mcp")))
}

/// Whether a service's server is the host's proxy: `kith serve mcp local|remote|composio ...` (the mirrored connector files).
fn host_proxy(spec: &Value) -> bool {
    let mcp = get(spec, "mcp");
    let args = arr(get(mcp, "args"));
    let word = |i: usize| args.get(i).and_then(Value::as_str);
    get(mcp, "command").as_str() == Some("kith")
        && word(0) == Some("serve")
        && word(1) == Some("mcp")
        && matches!(word(2), Some("local" | "remote" | "composio"))
}

/// The command of a server: a bare `kith` is this kernel's own `bin/kith`, so the proxy starts without kith on PATH.
fn mcp_command(kernel: &Path, spec: &Value) -> R<String> {
    let Some(cmd) = get(get(spec, "mcp"), "command").as_str() else {
        return die("a service spec has no mcp.command".to_owned());
    };
    Ok(if cmd == "kith" {
        kernel
            .join("bin")
            .join("kith")
            .to_string_lossy()
            .into_owned()
    } else {
        cmd.to_owned()
    })
}

/// `cmd_mcp_config(agent)`. `env` is the environment of the run (`os.environ`); the person comes from its `KITH_PERSON`.
/// A refusal (no such service, a damaged file, the core down) is the `Die` a `kith-auth` command would end with.
pub fn mcp_config(c: &Ctx, env: &Env, agent: &str, starter: &Starter) -> R<McpConfig> {
    let tables = Authority::open(c)?.tables()?;
    let mut s = Session::new(c, &tables, env.clone());
    let mut notes = Vec::new();
    let mut servers = Map::new();
    // the folders in the run's environment (default ones a real launch fills in included), both spellings; not the ones
    // `settings` below fills into its own copy
    let mut given = env.clone();
    crate::launch::assemble::sync_env(&mut given);
    for (svc, declared) in wanted(&s, agent)? {
        let Some(spec) = mcp_spec(&s, agent, &svc, declared, &mut notes)? else {
            continue;
        };
        // The host writes this file for a guest's own account alone (its mirror): the owner has connected nothing, so no
        // row of theirs, left over from an earlier connection, starts it.
        if is_owner(s.auth, &s.acting()) && truthy(get(get(&spec, "connector"), "guestOnly")) {
            notes.push(format!(
                "kith: {agent}: {svc} left out this run: you have not connected it, only a guest has"
            ));
            continue;
        }
        // A guest's server must go through the host's proxy (`kith serve mcp local|remote|composio`), which asks the host on every
        // call (G3); a key-injected stdio server has no such check, so it never starts for a guest.
        if !is_owner(s.auth, &s.acting()) && !host_proxy(&spec) {
            notes.push(format!(
                "kith: {agent}: {svc} left out this run: it does not go through the host, so it is not for a guest"
            ));
            continue;
        }
        let (profile, why, refused) = s.granted(agent, &svc, None)?;
        let Some(profile) = profile else {
            notes.push(if refused {
                format!("kith: {agent}: {svc} left out this run: {why}")
            } else {
                format!(
                    "kith: {agent} needs {svc} but has no grant; running without it (kith-auth grant {agent} {svc} <profile>)"
                )
            });
            continue;
        };
        // skip a server whose secrets don't resolve instead of failing at start
        if let Err(d) = s.secrets(&svc, &profile, agent, false) {
            notes.push(line(&d));
            notes.push(format!(
                "kith: {agent}: {svc} skipped this run, its secrets don't resolve (kith-auth ls)"
            ));
            continue;
        }
        // also skip a browser tool that can't drive the agent's profile
        let mut server_env = match s.settings(agent, &svc) {
            Ok(e) => e,
            Err(d) => {
                notes.push(line(&d));
                notes.push(format!("kith: {agent}: {svc} skipped this run"));
                continue;
            }
        };
        if let Some(p) = s.env.get("KITH_PERSON").filter(|p| !p.is_empty()) {
            // the server's own exec decides for the same person
            server_env.insert("KITH_PERSON".to_owned(), p.clone().into());
        }
        // An engine like Codex gives a server only what its entry lists: without the run's folders, the proxy of a run from
        // another home would take itself for the account's and reach its host (`hostlocal::which`). An `attach` server connects to
        // this home's per-profile browser the same way. What the run's environment holds, default folders a real launch fills
        // in included; not what `settings` fills into its own copy.
        if host_proxy(&spec) || truthy(get(&spec, "attach")) {
            for n in HOST_VARS {
                if let Some(v) = given.get(n).filter(|v| !v.is_empty()) {
                    server_env.insert(n.to_owned(), v.clone().into());
                }
            }
        }
        let mcp = get(&spec, "mcp");
        let mut start = vec![Value::String(mcp_command(&c.kernel, &spec)?)];
        // ${SECRET} stays as written: exec fills it at spawn
        let keep: Vec<String> = arr(get(&s.service(&svc, Some(agent))?, "secrets"))
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        start.extend(
            arr(get(mcp, "args"))
                .iter()
                .map(|a| s.expand_keep(a, &keep)),
        );
        servers.insert(
            svc.clone(),
            server(c, starter, agent, &svc, &start, server_env),
        );
    }
    Ok(McpConfig {
        config: json!({ "mcpServers": servers }),
        notes,
    })
}

/// One server's entry: how it starts and its settings.
fn server(
    c: &Ctx,
    starter: &Starter,
    agent: &str,
    svc: &str,
    cmd: &[Value],
    env: Map<String, Value>,
) -> Value {
    let mut args: Vec<Value> = Vec::new();
    let command = match starter {
        Starter::Script => c
            .kernel
            .join("bin")
            .join("kith-auth")
            .to_string_lossy()
            .into_owned(),
        Starter::Program(bin) => {
            args.extend(["kernel", "secrets"].map(Value::from));
            bin.clone()
        }
    };
    args.extend(["exec", "--for", agent, svc, "--"].map(Value::from));
    args.extend(cmd.iter().cloned());
    let mut out = Map::new();
    out.insert("command".to_owned(), command.into());
    out.insert("args".to_owned(), args.into());
    out.insert("env".to_owned(), Value::Object(env));
    Value::Object(out)
}

/// A refusal as `kith-auth` says it on stderr.
fn line(d: &Die) -> String {
    format!("kith-auth: {}", d.msg)
}

/// `kith kernel secrets mcp-config AGENT`: the config on stdout (one line, as `json.dumps` writes it), the notes on stderr.
pub(super) fn run(c: &Ctx, args: &[String]) -> R<super::Outcome> {
    let [agent] = args else {
        return Err(Die {
            msg: "mcp-config <agent>: see kith-auth --help".to_owned(),
            code: 2,
        });
    };
    let env: Env = std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let made = mcp_config(c, &env, agent, &starter_of(&env))?;
    Ok(super::Outcome {
        stdout: pyjson::dumps(&made.config) + "\n",
        stderr: made.notes.iter().flat_map(|n| [n.as_str(), "\n"]).collect(),
        code: 0,
    })
}

/// The verb `mcp-config` names its own program: the one running (it lists `secrets-exec` by being this build), unless the
/// rollback is set.
fn starter_of(env: &Env) -> Starter {
    let program = std::env::current_exe()
        .ok()
        .map(|e| e.to_string_lossy().into_owned());
    exec_program(
        program.as_deref(),
        env.get("KITH_SECRETS_EXEC").map(String::as_str),
        |_| true,
    )
}
