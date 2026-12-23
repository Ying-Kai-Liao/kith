//! `kith kernel launch settings|mcp`: the run settings and the MCP servers of a launch, from the `kith-kernel` crate.
//! This is the caller of the pure modules: it asks the programs that need asking (`kith-auth`, `claude`, `xcode-select`)
//! and passes what they said in. Not routed from `kith AGENT` yet.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, anyhow};
use kith_kernel::launch::{guest_engine, mcp, prompt, settings};
use serde_json::{Value, json};

use crate::kernel;

/// What `kith kernel launch settings|mcp` was asked.
#[derive(Default)]
pub struct Args {
    pub agent: String,
    pub person: Option<String>,
    pub mode: Option<String>,
    pub pkg: Option<PathBuf>,
    /// Pin the package first, as the launch does (`kith-pkg resolve`), and use the snapshot.
    pub snapshot: bool,
    pub kernel: Option<PathBuf>,
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub harness: Option<String>,
    pub kith_bin: Option<String>,
    pub plugins_json: Option<PathBuf>,
    pub terminal: bool,
    pub api_helper: Option<String>,
    pub once_id: Option<String>,
    /// The output of `kith-auth resolve` / `mcp-config` (a file), instead of running the command.
    pub resolve: Option<PathBuf>,
    pub granted: Option<PathBuf>,
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(prog).args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// What both verbs need: the folders, the agent's package and who the run is for.
struct Ctx {
    p: kith_kernel::paths::Paths,
    kernel: PathBuf,
    src_pkg: PathBuf,
    pkg: PathBuf,
    home: PathBuf,
    member: settings::Member,
    person: String,
}

fn context(a: &Args) -> Result<Ctx> {
    let home = kith_kernel::paths::process_home();
    let (p, kernel_dir) = match &a.kernel {
        Some(k) => (kith_kernel::paths::paths(&home, k, &kith_kernel::paths::process_env), k.clone()),
        None => (
            kernel::folders(&home),
            kernel::current_kernel().ok_or_else(|| anyhow!("kith: can't find the kernel folder (--kernel)"))?,
        ),
    };
    let src_pkg =
        prompt::agent_dir(&p, &kernel_dir, &a.agent).ok_or_else(|| anyhow!("kith: no agent named \"{}\".", a.agent))?;
    let mut pkg = a.pkg.clone().unwrap_or_else(|| src_pkg.clone());
    if a.snapshot {
        // If versioning itself breaks, the launch runs the live folder rather than not at all.
        let pinned = Command::new(kernel_dir.join("bin/kith-pkg")).args(["resolve", &a.agent]).output().ok();
        match pinned.filter(|o| o.status.success()).map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())) {
            Some(d) if d.join("prompt.md").is_file() => pkg = d,
            _ => eprintln!("kith: {}: package snapshot failed; running the live folder", a.agent),
        }
    }
    let person = a.person.clone().or_else(|| kith_kernel::paths::process_env("KITH_PERSON")).unwrap_or_default();
    let member = if person.is_empty() {
        settings::Member::owner()
    } else {
        // Who the run is for is `kith-auth resolve`'s to say (it moves into the core with the secrets).
        let text = if let Some(f) = &a.resolve {
            std::fs::read_to_string(f)?
        } else {
            {
                let o = Command::new(kernel_dir.join("bin/kith-auth"))
                    .args(["resolve", &a.agent])
                    .env("KITH_PERSON", &person)
                    .output()?;
                if !o.status.success() {
                    return Err(anyhow!(
                        "kith: can't check whether {person} may use {} (kith-auth resolve failed)",
                        a.agent
                    ));
                }
                String::from_utf8_lossy(&o.stdout).into_owned()
            }
        };
        let r: Value = serde_json::from_str(&text)?;
        let allowed =
            r.get("allowed").is_some_and(|v| v.as_i64().map_or_else(|| v.as_bool().unwrap_or(false), |n| n != 0));
        if !allowed {
            let why = r.get("why").and_then(Value::as_str).unwrap_or_default();
            return Err(anyhow!("kith: {why} (kith-auth member {} {person})", a.agent));
        }
        settings::Member::from_resolve(&r)
    };
    Ok(Ctx { p, kernel: kernel_dir, src_pkg, pkg, home, member, person })
}

/// The `harness:` of agent.md (`claude-code` is `claude`).
fn harness_of(a: &Args, pkg: &Path) -> String {
    if let Some(h) = a.harness.clone().filter(|h| !h.is_empty()) {
        return if h == "claude-code" { "claude".to_owned() } else { h };
    }
    let text = std::fs::read_to_string(pkg.join("agent.md")).unwrap_or_default();
    let mut lines = text.lines();
    let mut own = String::new();
    if lines.next() == Some("---") {
        for l in lines {
            if l == "---" {
                break;
            }
            if let Some(v) = l.strip_prefix("harness:") {
                v.trim().clone_into(&mut own);
                break;
            }
        }
    }
    match own.as_str() {
        "" | "claude-code" => "claude".to_owned(),
        _ => own,
    }
}

/// `claude --version`'s `X.Y.Z`.
fn claude_version() -> Option<String> {
    let out = run("claude", &["--version"])?;
    let first = out.lines().next()?;
    let v: String = first.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let parts: Vec<&str> = v.split('.').collect();
    (parts.len() >= 3 && parts.iter().take(3).all(|x| !x.is_empty())).then(|| parts[..3].join("."))
}

/// `kith kernel launch settings`.
pub fn print_settings(a: &Args) -> Result<()> {
    let c = context(a)?;
    let harness = harness_of(a, &c.pkg);
    if harness != "claude" && harness != "codex" {
        return Err(anyhow!("kith: {} runs on {harness}; --launch-json covers claude and codex only for now", a.agent));
    }
    let owner = c.member.owner;
    // A guest's run of an agent whose engine can't serve guests is switched to its guest engine, as the plan does
    // (launch/guest_engine.rs); a guest engine setting that can't serve guests is the refusal, exit 3.
    let harness = match guest_engine::switch_for(&c.p.machine, &a.agent, owner, &harness) {
        Ok(None) => harness,
        Ok(Some(to)) => {
            eprintln!("{}", guest_engine::notice(&a.agent, &c.person, &harness, &to));
            to
        }
        Err(why) => {
            eprintln!("kith: {} for {}: {why}", a.agent, c.person);
            std::process::exit(3);
        }
    };
    let claude = harness == "claude";
    let reg = prompt::Registry::load(&c.p.state).map_err(|e| anyhow!(e))?;
    let project = a.project.clone().unwrap_or_default();
    if !project.is_empty() && !reg.has(&project) {
        return Err(anyhow!("kith: unknown project '{project}'. Known: {}", reg.known().join(" ")));
    }
    let folders = settings::Folders::new(&c.p, &c.src_pkg, &a.agent, &c.member);
    settings::prepare_folders(&c.p, &folders, &c.member)?;
    let project_dirs = settings::project_dirs(&reg, &project, &c.home);
    let cwd = a
        .cwd
        .clone()
        .or_else(|| std::env::var("PWD").ok().filter(|d| !d.is_empty()))
        .or_else(|| std::env::current_dir().ok().map(|d| d.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let kith_bin = a
        .kith_bin
        .clone()
        .or_else(|| kith_kernel::paths::process_env("KITH_BIN").filter(|b| !b.is_empty()))
        .or_else(|| std::env::current_exe().ok().map(|e| e.to_string_lossy().into_owned()));
    let plugins_json = match &a.plugins_json {
        Some(f) => std::fs::read_to_string(f)?,
        None if claude => run("claude", &["plugin", "list", "--json"]).unwrap_or_else(|| "[]".to_owned()),
        None => "[]".to_owned(),
    };
    let developer_dir = if owner { String::new() } else { run("xcode-select", &["-p"]).unwrap_or_default() };
    let claude_version = if owner { None } else { claude_version() };
    let ctmp = if owner {
        String::new()
    } else {
        use sha2::{Digest as _, Sha256};
        let hash = |s: &str| {
            use std::fmt::Write as _;
            Sha256::digest(s.as_bytes()).iter().fold(String::new(), |mut a, b| {
                let _ = write!(a, "{b:02x}");
                a
            })
        };
        let uid = run("id", &["-u"]).and_then(|u| u.parse().ok()).unwrap_or(0);
        prompt::guest_tmp(&kith_kernel::paths::realpath(&c.p.machine), &c.member.id, uid, &hash)
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let guest_domains = if owner || !claude {
        Ok(vec![])
    } else {
        // A hung kith-auth must not hang the launch: a timeout is no answer, so the guest gets no extra domains (+ warning).
        let mut cmd = Command::new(c.kernel.join("bin/kith-auth"));
        cmd.args(["agent-access", &a.agent, "--json"]);
        let answer = kith_kernel::secrets::run_command_with_timeout(cmd, std::time::Duration::from_secs(20))
            .map(|o| o.trim_end_matches('\n').to_owned());
        settings::guest_domains(answer.as_deref())
    };
    let once_id = a.once_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    let mode = a.mode.clone().or_else(|| kith_kernel::paths::process_env("KITH_PERMISSION_MODE")).unwrap_or_default();
    // The room-ledger hooks run the program's verb when `room-ledger` is switched and the program lists it (as the launch does).
    let process_env: kith_kernel::launch::assemble::Env = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    let ledger_bin = kith_kernel::launch::assemble::ledger_hook_bin(&c.kernel, &process_env, kith_bin.as_deref());
    let cost_bin = kith_kernel::launch::assemble::cost_hook_bin(kith_bin.as_deref());
    let permit_bin = kith_kernel::launch::assemble::permit_hook_bin(&c.kernel, &process_env, kith_bin.as_deref());
    let threads_bin = kith_kernel::launch::assemble::threads_hook_bin(&c.kernel, &process_env, kith_bin.as_deref());
    // It only narrows a run for anyone but the owner, as in a launch.
    let folder_project = if owner {
        Ok(String::new())
    } else {
        let ctx = kith_kernel::project::Ctx {
            state: c.p.state.clone(),
            home: c.home.clone(),
            cwd: cwd.clone().into(),
            guest: None,
        };
        kith_kernel::project::folder(&ctx, None).map(Option::unwrap_or_default)
    };
    let fence_bin = kith_kernel::launch::assemble::fence_program(kith_bin.as_deref());
    let input = settings::Input {
        agent: &a.agent,
        paths: &c.p,
        kernel: &c.kernel,
        src_pkg: &c.src_pkg,
        pkg: &c.pkg,
        member: &c.member,
        claude,
        caller_mode: &mode,
        project: &project,
        folder_project: folder_project.as_deref().map_err(String::as_str),
        project_dirs: &project_dirs,
        cwd: &cwd,
        user_home: &c.home,
        kith_bin: kith_bin.as_deref(),
        fence_bin: fence_bin.as_deref(),
        ledger_bin: ledger_bin.as_deref(),
        cost_bin: cost_bin.as_deref(),
        permit_bin: permit_bin.as_deref(),
        threads_bin: threads_bin.as_deref(),
        plugins_json: &plugins_json,
        owner_terminal: a.terminal,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: a.api_helper.as_deref().unwrap_or_default(),
        once_id: &once_id,
        developer_dir: &developer_dir,
        ctmp: &ctmp,
        claude_version: claude_version.as_deref(),
        guest_domains: guest_domains.as_deref().map_err(String::as_str),
        windows: false,
        env: &kith_kernel::paths::process_env,
    };
    match settings::build(&input) {
        Ok(o) => {
            for w in &o.warnings {
                eprintln!("{w}");
            }
            println!(
                "{}",
                json!({
                    "settings": o.settings, "permission_mode": o.permission_mode, "allowed_tools": o.allowed_tools,
                    "add_dirs": o.add_dirs, "disable_slash_commands": o.disable_slash_commands, "cwd": o.cwd,
                })
            );
            Ok(())
        }
        Err(r) => {
            eprintln!("{}", r.message);
            std::process::exit(r.code);
        }
    }
}

/// The core's door for the secrets module: a switched Mac's tombstone of auth.json is answered by the core, in process
/// (`kith_kernel::secrets::Authority`).
pub(crate) fn install_core() {
    kith_kernel::secrets::install_core(std::sync::Arc::new(crate::threads_cmd::Loopback {
        kernel: PathBuf::new(),
        home: PathBuf::new(),
    }));
}

/// `kith kernel launch mcp`.
pub fn print_mcp(a: &Args) -> Result<()> {
    install_core();
    let c = context(a)?;
    let kith_bin = a.kith_bin.clone().or_else(|| kith_kernel::paths::process_env("KITH_BIN").filter(|b| !b.is_empty()));
    let process_env: kith_kernel::launch::assemble::Env = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    // Deliberately fail-closed (guest-own-connectors I2): this command prints the owner's servers; a guest's launch asks
    // `mcp_config` itself in `launch::plan` (`guest_gets_connectors`), so here a guest gets the permit server alone.
    let granted: Option<Value> = if c.member.owner {
        if let Some(f) = &a.granted {
            Some(serde_json::from_str(&std::fs::read_to_string(f)?)?)
        } else {
            // The shared services this agent is granted, in process: the same code the launch runs.
            let mut sctx = kith_kernel::secrets::Ctx::from_process(&c.kernel);
            sctx.person = Some(c.person.clone()).filter(|p| !p.is_empty());
            let program =
                kith_bin.clone().or_else(|| std::env::current_exe().ok().map(|e| e.to_string_lossy().into_owned()));
            let starter = kith_kernel::secrets::exec_program(
                program.as_deref(),
                process_env.get("KITH_SECRETS_EXEC").map(String::as_str),
                |b| kith_kernel::launch::assemble::knows_module(b, "secrets-exec"),
            );
            match kith_kernel::secrets::mcp_config(&sctx, &process_env, &a.agent, &starter) {
                Ok(made) => {
                    made.notes.iter().for_each(|n| eprintln!("{n}"));
                    Some(made.config)
                }
                Err(d) => {
                    eprintln!("kith: {}: no shared services this run (kith-auth: {})", a.agent, d.msg);
                    None
                }
            }
        }
    } else {
        None
    };
    let permit_bin = kith_kernel::launch::assemble::permit_hook_bin(&c.kernel, &process_env, kith_bin.as_deref());
    let merged = mcp::merged(c.member.owner, permit_bin.as_deref(), &c.kernel, granted.as_ref(), &c.pkg)
        .map_err(|e| anyhow!(e))?;
    println!("{}", json!({ "mcp_servers": merged["mcpServers"] }));
    Ok(())
}

/// `kith kernel launch-exec AGENT [--kernel DIR] ARGS...` (also `kith kernel launch AGENT --exec ARGS...`): a one-shot run in this
/// process (`kith_kernel::launch::exec`), with the exit code `kith AGENT "task"` gives. The router passes `--kernel DIR` right after
/// the agent, and only there, so a task that says `--kernel` is a task.
pub fn run_exec(args: &[String]) -> i32 {
    install_core();
    let Some((agent, rest)) = args.split_first() else {
        eprintln!("usage: kith kernel launch-exec AGENT [--kernel DIR] ARGS...");
        return 2;
    };
    let (kernel_dir, rest) = match rest {
        [flag, dir, tail @ ..] if flag == "--kernel" => (Some(PathBuf::from(dir)), tail),
        _ => (None, rest),
    };
    let Some(kernel_dir) = kernel_dir.or_else(kernel::current_kernel) else {
        eprintln!("kith: can't find the kernel folder (--kernel)");
        return 1;
    };
    let env: kith_kernel::launch::assemble::Env = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    let door = crate::threads_cmd::Loopback { kernel: kernel_dir.clone(), home: kith_kernel::paths::process_home() };
    let deps = kith_kernel::launch::exec::Deps { host: &door, core: Some(&door), held: Some(&HeldPort) };
    let mut line = vec![agent.clone()];
    line.extend(rest.iter().cloned());
    kith_kernel::launch::exec::run(&line, &kernel_dir, env, &deps)
}

/// `kith kernel launch AGENT --launch-json [flags]`: the whole launch object (`kith_kernel::launch::assemble`), with the
/// exit code `kith AGENT --launch-json` gives. `--kernel DIR` names the kernel folder (the router passes it).
pub fn print_whole(args: &[String]) -> i32 {
    use std::io::Write as _;
    // `kith kernel launch AGENT --exec ARGS...`: the run itself, not the object.
    if let Some(at) = [1, 3].into_iter().find(|i| args.get(*i).is_some_and(|a| a == "--exec")) {
        let mut rest = args.to_vec();
        rest.remove(at);
        return run_exec(&rest);
    }
    install_core();
    let mut rest: Vec<String> = args.to_vec();
    let mut kernel_dir: Option<PathBuf> = None;
    if let Some(i) = rest.iter().position(|a| a == "--kernel")
        && i + 1 < rest.len()
    {
        kernel_dir = Some(PathBuf::from(rest[i + 1].clone()));
        rest.drain(i..i + 2);
    }
    let Some((agent, flags)) = rest.split_first() else {
        eprintln!("usage: kith kernel launch AGENT --launch-json [flags]");
        return 2;
    };
    let Some(kernel_dir) = kernel_dir.or_else(kernel::current_kernel) else {
        eprintln!("kith: can't find the kernel folder (--kernel)");
        return 1;
    };
    let env: kith_kernel::launch::assemble::Env = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    if flags.iter().any(|f| f == "--plan-exec") {
        return print_exec_plan(agent, flags, &kernel_dir, env);
    }
    match kith_kernel::launch::assemble::launch(agent, flags, &kernel_dir, env) {
        Ok(json) => {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{json}");
            let _ = out.flush();
            0
        }
        Err(code) => code,
    }
}

/// `kith kernel launch AGENT --plan-exec [--held] [flags] [task]`: a debug verb for the difftest, not a program's interface. It plans
/// a run in this terminal (what the one-run path will start) and prints what that run is given: whether it is the owner's terminal,
/// Claude's arguments and the run's account variables.
fn print_exec_plan(agent: &str, flags: &[String], kernel_dir: &Path, env: kith_kernel::launch::assemble::Env) -> i32 {
    use kith_kernel::launch::{args, assemble, plan};
    let flags: Vec<String> = flags.iter().filter(|f| *f != "--plan-exec").cloned().collect();
    let held = flags.iter().any(|f| f == "--held");
    let json_out = flags.iter().any(|f| f == "--json");
    let flags: Vec<String> = flags.into_iter().filter(|f| f != "--held" && f != "--json").collect();
    let task = assemble::parse_args(&flags).task;
    let mode = plan::Mode::Exec(plan::ExecOpts::from_process(task, held, ""));
    match plan::plan(agent, &flags, kernel_dir, env, &mode) {
        Ok(p) => {
            let keep = [
                "KITH_PROVIDER",
                "KITH_ACCOUNT",
                "KITH_ACCOUNT_ID",
                "KITH_ACCOUNT_VAR",
                "KITH_RUN_OUTBOX",
                "KITH_CALL_KEY",
                "KITH_CALL_CHAT",
            ];
            let env: serde_json::Map<String, Value> =
                keep.iter().filter_map(|k| p.env.get(*k).map(|v| ((*k).to_owned(), json!(v)))).collect();
            if json_out {
                let out = json!({"owner_terminal": p.owner_terminal, "harness": p.harness, "claude_args": args::claude_args(&p), "env": env});
                println!("{out}");
            } else {
                // The line the difftest's fake `claude` prints for the bash entry's run.
                let var = p.env.get("KITH_ACCOUNT_VAR").and_then(|v| p.env.get(v)).cloned().unwrap_or_default();
                let get = |k: &str| p.env.get(k).cloned().unwrap_or_default();
                println!(
                    "claude-run account_id={} provider={} cfg={var}",
                    get("KITH_ACCOUNT_ID"),
                    get("KITH_PROVIDER")
                );
            }
            0
        }
        Err(code) => code,
    }
}

/// The held terminals' two clients for `kith AGENT --held` in this process: the core's owner socket (`kith kernel core-call`) and the
/// attach client (`kith kernel attach`), without the two processes the script started.
pub struct HeldPort;

#[cfg(unix)]
impl kith_kernel::launch::held::Port for HeldPort {
    fn call(&self, method: &str, params: &Value) -> kith_kernel::launch::held::Call {
        use crate::core_front::CallEnd;
        use kith_kernel::launch::held::Call;
        match crate::core_front::core_call_open(method, params) {
            CallEnd::Answered(v) => Call::Answered(v),
            CallEnd::Refused(why) => Call::Refused(why),
            CallEnd::NoAnswer(why, code) => Call::NoAnswer(why, code),
        }
    }

    fn attach(&self, endpoint: &Path, ticket: &str, observer: bool, takeover: bool) -> (i32, String) {
        use std::sync::{Arc, Mutex};
        /// What the client writes after raw mode is off, kept for the launcher to read.
        struct Notes(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Notes {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let key =
            std::env::var("KITH_DETACH_KEY").ok().filter(|k| !k.is_empty()).unwrap_or_else(|| "ctrl-\\".to_owned());
        let detach_key = match kith_attach::parse_detach_key(&key) {
            Ok(k) => k,
            Err(e) => return (2, e),
        };
        let opts = kith_attach::Opts {
            ticket: ticket.trim().to_owned(),
            role: if observer { kith_attach::Role::Observer } else { kith_attach::Role::Owner },
            takeover,
            detach_key,
            // The keys come from the controlling terminal: stdin is whatever the launcher had.
            tty_input: true,
        };
        let notes = Arc::new(Mutex::new(Vec::new()));
        let rc = kith_attach::run_with_notes(endpoint, &opts, Box::new(Notes(notes.clone())));
        let text =
            String::from_utf8_lossy(&notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).into_owned();
        (rc, text)
    }
}
