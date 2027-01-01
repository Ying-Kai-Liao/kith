//! `kith-serve`: runs coding-agent bots over ACP and serves the Kith apps.

// The Windows host is mid-port (docs/plans/windows-owner.md): host.sock, the kernel verbs and the claim signals are
// Unix-only, so what only they call is unused here, and the stubs that stand in for them have no awaits or returns to
// use. Each package that ports one removes its part of this; the Unix build keeps every one of these lints.
#![cfg_attr(
    not(unix),
    allow(dead_code, unused_imports, clippy::unused_async, clippy::unused_async_trait_impl, clippy::unnecessary_wraps)
)]

mod access;
mod account_store;
mod agent;
mod analytics;
mod api;
mod ask_cmd;
mod background;
mod calls;
mod cards;
mod channels;
mod chat;
mod compat;
mod core_front;
mod delegation;
mod deliver;
mod detached;
mod doors;
mod engine_run;
mod environment;
mod feed;
mod followups;
mod health;
mod hqmem;
mod hub;
mod jsonlog;
mod kernel;
mod kernel_windows;
#[cfg(unix)]
mod launch_cmd;
#[cfg(unix)]
mod lifecycle_cmd;
mod limits;
mod logs_cmd;
mod market;
mod mcp;
mod page_cmd;
#[cfg(unix)]
mod pkg_cmd;
mod prompter;
mod remote;
mod rename_cmd;
mod rich_card;
mod room_routines;
mod routines;
mod run_outbox;
mod runauth;
mod runonce;
mod samples;
mod screen;
#[cfg(unix)]
mod self_sync;
mod service;
mod shell;
mod steps;
#[cfg(unix)]
mod steps_cmd;
mod store;
mod supervise;
mod swr;
mod team;
mod terminal;
#[cfg(unix)]
mod threads_cmd;
mod tui;
mod update;
mod usage;
mod usage_core;
mod voice;
mod voice_local;
mod wake;
mod wake_cmd;
mod watchdog;

use agent::backends;
use remote::identity;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use kith_kernel::hostlocal::which::Use;
use serde_json::json;
use std::fmt::Write as _;
use std::future::IntoFuture;
use std::io::Read;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Poison-tolerant locking. Every critical section in the host is a short,
/// self-contained update, so a panic elsewhere never leaves the data half
/// written — and a daemon must not wedge every later caller over one panic.
pub trait LockExt<T> {
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One shared HTTP client (connection pool + TLS config) for the whole process.
pub fn http() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        // Only fails without system CA certificates (bare containers).
        reqwest::Client::builder().build().expect("TLS setup failed: install the ca-certificates package")
    });
    &CLIENT
}

#[derive(Parser)]
#[command(name = "kith-serve", version, about = "Kith host: runs your coding-agent bots and serves the Kith phone app")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Sub>,
}

#[derive(Subcommand)]
enum Sub {
    /// Run the host in the foreground (what the background service runs).
    #[command(alias = "run")]
    Serve {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// Address to bind. Defaults to all interfaces so the phone can reach it over Tailscale/LAN.
        #[arg(long, default_value = "0.0.0.0")]
        bind: String,
        /// Run the host as a child and pass signals on (what a launchd job behind a launcher runs); see `supervise.rs`.
        #[arg(long)]
        supervise: bool,
    },
    /// Take the Feed picture of an html page with the bundled helper (Mac only): a 720x420 PNG.
    Shoot { html: std::path::PathBuf, out: std::path::PathBuf },
    /// Show a one-time pairing QR code for the Kith iOS app (the host must be running).
    Pair {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// Print machine-readable JSON instead of a QR code.
        #[arg(long)]
        json: bool,
    },
    /// This computer's identity and local API details (for SSH setups).
    Info {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[arg(long)]
        json: bool,
    },
    /// Read the host's JSON log (host.jsonl): filter by time, person, room, bot, run, level, module or text, or
    /// `--summary` to count what repeats. Read-only; works while the host is down.
    Logs {
        /// Only events since a span back from now (30s, 10m, 2h, 1d) or a time (2026-12-13T03:00:00Z).
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        person: Option<String>,
        #[arg(long)]
        room: Option<String>,
        #[arg(long)]
        bot: Option<String>,
        /// The events of one bot run: tagged with this run id (its `bot run started`, `hq start` and `bot run ended` or `bot run failed`).
        #[arg(long)]
        run: Option<String>,
        /// This level and above: error, warn, info or debug.
        #[arg(long)]
        level: Option<String>,
        /// Events whose module path contains this.
        #[arg(long)]
        module: Option<String>,
        /// Events with this text (not case sensitive) in the message or any text field.
        #[arg(long)]
        grep: Option<String>,
        /// Group by module and message and count, with the first and last time of each.
        #[arg(long)]
        summary: bool,
        /// Print the events (or groups) as JSON lines.
        #[arg(long)]
        json: bool,
        /// The newest N events shown.
        #[arg(long, default_value_t = logs_cmd::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// List or revoke the devices allowed to use this computer.
    Devices {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[command(subcommand)]
        action: Option<DevicesAction>,
    },
    /// List, approve or deny account devices asking to use this computer.
    Access {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[command(subcommand)]
        action: Option<AccessAction>,
    },
    /// Show or change the Kith cloud (reach this computer from anywhere).
    Cloud {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        #[arg(long)]
        disable: bool,
        /// How devices on this computer's account get in: `code` (compare the 6-digit code,
        /// the default) or `auto` (no check: anyone who gets into the account, or controls
        /// the cloud, can then add a device).
        #[arg(long, value_parser = ["code", "auto"])]
        approval: Option<String>,
        /// Accept the owner the cloud now names for this computer (or one set from the cloud): asks
        /// you to type the account at this terminal, and refuses when stdin is not a terminal.
        #[arg(long)]
        confirm_owner: bool,
    },
    /// Pair with another computer of this account (Mac link), list them, or answer one asking to pair with this one.
    Link {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// The other computer, by name or id. Without it, lists the account's computers and who asks to pair.
        computer: Option<String>,
        /// Allow a computer asking to pair with this one, by typing the code it shows (asked for when left out).
        /// Refused when stdin is not a terminal. Name the computer before the flag (`kith link NAME --accept`):
        /// after it, the name would be read as the code.
        #[arg(long, num_args = 0..=1, value_name = "CODE", conflicts_with = "deny")]
        #[allow(clippy::option_option)] // clap's flag with an optional value
        accept: Option<Option<String>>,
        /// Refuse a computer asking to pair with this one.
        #[arg(long)]
        deny: bool,
    },
    /// End this computer's pairing with another one, both ways.
    Unlink {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        computer: String,
    },
    /// Post one of every card into a "Samples" chat (replacing the last one); their buttons do nothing.
    SampleCards {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
    /// Install and start the host as a background service (launchd / systemd --user).
    Install {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
    /// Stop and remove the background service.
    Uninstall,
    /// Stop the background service, keeping its configuration and all data.
    Stop,
    /// Update a standalone host, or inspect/configure its automatic updates.
    Update {
        #[arg(long, conflicts_with_all = ["status", "worker"])]
        check: bool,
        /// Read update progress without checking or installing a release.
        #[arg(long, conflicts_with = "worker")]
        status: bool,
        #[arg(long, value_parser = ["on", "off"], conflicts_with_all = ["check", "status", "worker"])]
        auto: Option<String>,
        /// Allow a manual update to interrupt active bots (their sessions resume).
        #[arg(long)]
        force: bool,
        /// Install even if this release stops serving the paired iPhones' app (they then ask
        /// for an app update).
        #[arg(long)]
        skip_app_check: bool,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        worker: bool,
    },
    /// The versions this host works with (JSON), asked of a downloaded update before installing it.
    #[command(hide = true)]
    Compat,
    /// Show whether the host is installed and running.
    Status {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
    /// Claude Code statusLine command: forwards usage limits to the host, then prints
    /// the wrapped command's status line (`statusline -- <command>`) or a short default.
    Statusline {
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        #[arg(last = true)]
        wrapped: Vec<String>,
    },
    /// Rotate the local API token used by this computer's own apps and helpers.
    ResetToken,
    /// Message your bots from this terminal.
    Tui {
        /// Host to connect to (default: this computer). The API only answers local
        /// callers: for another computer, forward its port with `ssh -L` and use the tunnel.
        #[arg(long)]
        url: Option<String>,
        /// Token for `--url` (default: this computer's `~/.kith/serve/token`).
        #[arg(long, env = "KITH_SERVE_TOKEN", hide_env_values = true)]
        token: Option<String>,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// Agent turns each message to a group may cause, rounds included (default 10).
        #[arg(long)]
        budget: Option<i64>,
    },
    /// npm on this computer's Node, else on Kith's own (downloaded first): what setup
    /// terminals install npm CLIs with.
    #[command(hide = true)]
    Npm {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Add Kith's own Node.js, for agents that run on it (an agent's setup step).
    #[command(hide = true)]
    Node,
    /// Check and version the agents' memory files: `check`, `log`, `diff`, `undo`, `forget`.
    Memory {
        #[command(subcommand)]
        cmd: hqmem::Cmd,
    },
    /// Where Kith's folders are (the same answer as the kernel's `lib/kith_paths.py`): one `NAME  folder` per line.
    Paths {
        /// Print JSON, with the old HQ_ names too.
        #[arg(long, conflicts_with = "sh")]
        json: bool,
        /// Print `export NAME=folder` lines for bash.
        #[arg(long)]
        sh: bool,
        /// The kernel folder, for the fallback when neither ~/kith nor ~/hq exists (default: the one this program finds).
        #[arg(long, hide = true)]
        kernel: Option<std::path::PathBuf>,
    },
    /// The kernel's rules in Rust, as the `kith` router in `kernel/bin/kith` calls them.
    #[command(hide = true)]
    Kernel {
        #[command(subcommand)]
        cmd: KernelCmd,
    },
    /// Built-in MCP servers that bots are started with (stdio).
    #[command(hide = true)]
    Mcp {
        #[command(subcommand)]
        server: McpServer,
    },
}

#[derive(Subcommand)]
enum DevicesAction {
    /// Show every allowed device (the default).
    List,
    /// Remove a device's access; it disconnects at once.
    Revoke { key: String },
}

#[derive(Subcommand)]
enum AccessAction {
    /// Show pending requests with the code each device shows (the default).
    List,
    /// Approve a request, by its id or by the 6-digit code shown on the device.
    Approve { request: String },
    /// Deny a request.
    Deny { request: String },
}

#[derive(Subcommand)]
enum McpServer {
    /// Launch a local connector without exposing its credentials in ACP config.
    Local {
        #[arg(long)]
        connector: String,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
    /// Share files with the user (an hq agent's way to send an image or a document in its chat).
    Files {
        #[arg(long)]
        bot: String,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
        /// Offer `send_file` alone: a run for a room with other people.
        #[arg(long)]
        send_only: bool,
    },
    /// One connected Composio app, for an agent that was given `composio-<toolkit>`.
    Composio {
        #[arg(long)]
        connector: String,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
    /// A remote connector, with its sign-in handled by the host.
    Remote {
        #[arg(long)]
        connector: String,
        /// `Header=VAR`, repeatable: send the header with the value of environment variable VAR (filled by `kith-auth
        /// exec`) instead of asking the host for it.
        #[arg(long = "header-env")]
        header_env: Vec<String>,
        /// `Header=VAR`, repeatable: like `--header-env`, but a missing or empty VAR means the header is not sent (a key
        /// added after the keys moved, which an account may not hold).
        #[arg(long = "header-env-optional")]
        header_env_optional: Vec<String>,
        #[arg(long, default_value_t = service::DEFAULT_PORT)]
        port: u16,
    },
}

/// The database id + local API token live in the database; the token is mirrored to
/// `~/.kith/serve/token` (0600) for local helpers like the statusline command.
fn open_store() -> Result<(store::Store, String, String)> {
    let dir = service::data_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let db = dir.join("serve.db");
    let store = store::Store::open(&db).with_context(|| format!("opening {}", db.display()))?;
    let host_id = if let Some(v) = store.kv_get("host_id") {
        v
    } else {
        let v = uuid::Uuid::new_v4().to_string();
        store.kv_set("host_id", &v)?;
        v
    };
    let token = match store.kv_get("token") {
        Some(v) => v,
        None => rotate_token(&store)?,
    };
    Ok((store, host_id, token))
}

fn rotate_token(store: &store::Store) -> Result<String> {
    let t = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    store.kv_set("token", &t)?;
    write_token_file(&t)?;
    Ok(t)
}

fn write_token_file(token: &str) -> Result<()> {
    let path = service::data_dir().join("token");
    // Written aside and renamed, so a reader never sees the file empty or half-written.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, token).with_context(|| format!("writing {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("restricting {}", tmp.display()))?;
    }
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// What `kith kernel <module> ...` can be asked.
// Their Unix-only verbs refuse before reading these fields on Windows.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Subcommand)]
enum KernelCmd {
    /// The interface version and modules of this build: `{"abi":1,"modules":[...]}`.
    Version,
    /// Where Kith's folders are, as `kith paths`.
    Paths {
        #[arg(long, conflicts_with = "sh")]
        json: bool,
        #[arg(long)]
        sh: bool,
        /// The kernel folder, for the fallback when neither ~/kith nor ~/hq exists (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
    },
    /// Makes (or migrates) this Mac's core database, as the daemon's first start would, and releases it. The difftest uses it
    /// to run the same corpus through an embedded core.
    ///
    /// `--authority` also imports auth.json's access tables and the Keychain items its profiles name into the core database and the
    /// secrets envelope (M2-8): idempotent, a backup first, refuses rather than store a different answer. `--dry-run`
    /// prints what it would do and writes nothing; `--force` replaces authority rows the core already holds.
    #[command(hide = true)]
    CoreMigrate {
        #[arg(long)]
        authority: bool,
        #[arg(long, requires = "authority")]
        dry_run: bool,
        #[arg(long, requires = "authority")]
        force: bool,
    },
    /// The cutover framework (M3-10a): `step MODULE [--dry-run] [--force]`, `rollback MODULE [--force]`, `status`,
    /// `check MODULE`, `modules`. `kith migrate step|status` and `kith rollback` run it. No module is registered yet.
    #[command(hide = true)]
    Cutover {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// Runs the daemon front alone, in the foreground (what `kith serve` starts inside itself); ends when stdin closes.
    #[command(hide = true)]
    CoreDaemon,
    /// The daemon, its owner socket and the holder, or why there is no daemon and the verb that recovers it.
    #[command(hide = true)]
    CoreStatus {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// The coding engines an agent can run on: installed or not, and how to install or sign in.
    Engines {
        /// Print JSON.
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        action: Option<EnginesAction>,
    },
    /// Backup-chain entries and the main account: readiness and the environment they launch with (read-only; the same
    /// answers as the kernel's `lib/kith_accounts.py`).
    Accounts {
        /// The kernel folder (default: the one this program finds).
        #[arg(long, global = true)]
        kernel: Option<std::path::PathBuf>,
        #[command(subcommand)]
        action: AccountsAction,
    },
    /// How far a chain of `kith ask`s may go: the hop caps and the chain cost cap, read-only (the answers of `kith-ask`'s
    /// own checks; not routed from `kith ask` yet).
    Delegation {
        /// The kernel folder (default: the one this program finds).
        #[arg(long, global = true)]
        kernel: Option<std::path::PathBuf>,
        #[command(subcommand)]
        action: DelegationAction,
    },
    /// Who may use which agent, and with what settings: the read half of `kith-auth` (`resolve`, `may`; a "just this once"
    /// helper grant is used up by `resolve --take-once`). Prints what `kith-auth` prints, with its exit codes.
    // -h/--help belong to kith-auth's own usage text, so clap must not answer them.
    #[command(disable_help_flag = true)]
    Secrets {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        /// `resolve <agent> [--person ID] [--via CALLER] [--take-once] [--json]`, `may <id> <agent> [--via CALLER] [--once]`,
        /// `mcp-config <agent>` or `exec [--for AGENT] <service> -- CMD...` (a shared MCP server started with its keys).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith account list|pick|out|clear|usage`, plus `state` and `started` for the Python readers:
    /// the accounts' state in the file, or in the core once `kith migrate step accounts` moved it.
    // -h/--help belong to the usage text of `kith kernel account-state`, so clap must not answer them.
    #[command(name = "account-state", disable_help_flag = true)]
    AccountState {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// `kith account ...`, every verb of the command (the program's own; `kernel/bin/kith-account` is gone): the state ones (`list|pick|out|clear|usage`) and the ones that
    /// write the set (`add|login|remove|order|move|set|policy|pin|unpin|cross-harness|migrate|use|backup`). `add` and `remove`
    /// with `--json` return the login command and run nothing; without it the harness's own login runs.
    // -h/--help belong to the usage text of `kith kernel account`, so clap must not answer them.
    #[command(disable_help_flag = true)]
    Account {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// What Claude Code usage costs, every verb of the former `kernel/bin/kith-cost`: the launch's and the apps' (`limit`, `spent`, `usage --json`,
    /// `agent NAME --json`, `members`, `bots --json`, `sync`), the ledger's writers (`tag`, `record`) and the text reports.
    /// Prints what `kith-cost` prints, with its exit codes. `kith cost` routes here (through `bin/kith`'s `kith_cost`).
    // -h/--help belong to kith-cost's own usage text, so clap must not answer them.
    #[command(disable_help_flag = true)]
    Cost {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// The people you invited and the app invites that bring them in, the command line of `kernel/bin/kith-people`:
    /// `people [ls|show ID] [--json]` (read from `kith-auth`) and `invite add|ls|revoke` (through the running host). One verb
    /// for both, as the script is: the first word says which (`people` or `invite`). Prints what `kith-people` prints,
    /// with its exit codes. Not routed from `kith` yet.
    // -h/--help belong to kith-people's own usage text, so clap must not answer them.
    #[command(disable_help_flag = true)]
    People {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// The writer claim of a Claude session and the session registry: `record`, `resolve`, `claim`, `terminal`, `proc`,
    /// `sweep` as `kernel/bin/kith-sessions` runs them, plus `release`, `release-pid`, `holder`, `epoch`, `pick` and `latest` (`bin/kith` and `kith-core.sh` route all of them but `run`).
    // -h/--help belong to kith-sessions' own usage text, so clap must not answer them.
    #[command(disable_help_flag = true)]
    Threads {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// What Kith does with a session no process runs, as `kernel/bin/kith-lifecycle` does: `sweep [--session SID] [--at-sleep]`
    /// (compact, sleep or end, under the writer claim), `status SID`, `intent SID WHY PID`. Routed from the script while `lifecycle` is
    /// switched.
    // argparse's own usage and errors (exit 2) belong to the verb, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Lifecycle {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith ask` as a client of the core's ask rows (retire-python P2-3): the verbs of `kernel/bin/kith-ask`, with its words and exit codes.
    /// `kernel/bin/kith-ask` hands its command line here when this program lists `ask-ledger` and the `asks` module is switched.
    // kith-ask's own usage errors belong to the verb, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Ask {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith wake` as a client of the core's wake rows, for a Mac whose wake queue is the core's (`kernel/bin/kith` routes it here
    /// then; no Python): `enqueue`, `withdraw`, `withdraw-person`, `take`, `done`, `back`, `wait`, `status`, `ls` as `kernel/bin/kith-wake`
    /// prints them; `drain` and `deliver` do nothing (the host ticks the queue).
    // kith-wake's own usage errors (exit 2) belong to the verb, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Wake {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith rename OLD NEW`: a client of the core's `agents.rename` row (the core re-keys every row held under the agent's name and
    /// records `old -> new`). `kernel/bin/kith` routes `kith rename` here when the program lists the `rename` module.
    // The verb's own usage (exit 2) belongs to it, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Rename {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith kind list|show|check|path`: the work kinds of the kernel folder (local and pure; nothing in a kind is run).
    /// `kernel/bin/kith` routes `kith kind` here when the program lists the `kinds` module.
    // The verb's own usage (exit 2) belongs to it, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Kind {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith page show|bind|fill`: a client of the core's `page.*` rows (a project's kind, its sections and their data).
    /// `kernel/bin/kith` routes `kith page` here when the program lists the `pages` module.
    // The verb's own usage (exit 2) belongs to it, so clap must not answer -h.
    #[command(disable_help_flag = true)]
    Page {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// The kith project of a directory (`kernel/bin/project-id` is a stub that runs this; a guest run asks the host over the run socket).
    #[command(name = "project-id", disable_help_flag = true)]
    ProjectId {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The Pre/PostToolUse hook of `kernel/bin/kith-room-ledger` (the launch registers it as the hook; the hook JSON is on stdin).
    #[command(name = "room-ledger", disable_help_flag = true)]
    RoomLedger {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The guest read fence (`kernel/lib/kith_readfence.py`): the `PreToolUse` hook JSON on stdin, `--root DIR` for each folder the
    /// run may read; prints a deny decision or nothing. A launch writes this as the hook when it knows a kith binary.
    #[command(disable_help_flag = true)]
    Readfence {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// The guest tool fence (`kernel/lib/kith_toolfence.py`): the `PreToolUse` hook JSON on stdin; prints a deny decision or
    /// nothing. A launch of a run that is not the owner's writes this as a hook with no matcher.
    #[command(disable_help_flag = true)]
    Toolfence {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith-pkg resolve`: the pinned package folder a run starts from (routed from `kith` while `pkg` is switched).
    #[command(disable_help_flag = true)]
    Pkg {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// `kith self begin|apply|undo`: an agent changes its own package through one step (`kith_kernel::pkg::selfedit`).
    /// `kernel/bin/kith` routes `kith self` here when the program lists the `self-edit` module.
    #[command(name = "self", disable_help_flag = true)]
    SelfEdit {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// `kith kernel steps run <agent> [<step>] | --all` and `status`: a role's declared steps (capabilities.yaml `steps:`), run from its
    /// pinned snapshot outside any sandbox with the granted service's secret. Owner only, never from inside a run.
    #[command(disable_help_flag = true)]
    Steps {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// `kernel/bin/kith-permit`'s command-line verbs: `issue AGENT SESSION PID`, `denied --dir DIR`, `once --dir DIR` and
    /// `apply SETTINGS_FILE`; any other line is the stdio MCP server (`approve`, `request_access`, `request_secret`, `report_bug`,
    /// `ask_helper`, `run_door`). Prints what `kith-permit` prints, with its exit codes. Routed from `kith` while `permit` is switched.
    #[command(disable_help_flag = true)]
    Permit {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// What a launch assembles, one piece at a time (not routed from `kith AGENT` yet).
    Launch {
        #[command(subcommand)]
        what: LaunchCmd,
    },
    /// `AGENT [--kernel DIR] ARGS...`: a one-shot run in this process (`kith AGENT "task"`), the claims and the engine of
    /// `kernel/bin/kith`'s one-shot branch. `kernel/bin/kith` routes to it while `launch-exec` is in `lib/core-switched.txt`.
    #[command(name = "launch-exec", hide = true, disable_help_flag = true)]
    LaunchExec {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// kith's own settings, the command line of `kernel/lib/kith_settings.py`: `KEY [AGENT]`, `call_model`, `accounts`, `pin`,
    /// `limit AGENT`, `delegation.chain_cost_cap_usd`, `cap MODE CAPS_FILE`, `reads-others CAPS_FILE`, `network-open CAPS_FILE`
    /// and the writes `set permission_mode|call_model|at_limit [AGENT] VALUE`, `set limit AGENT N|none`,
    /// `set delegation.chain_cost_cap_usd N|none|default`. Prints what `kith_settings.py` prints, with its exit codes. Not
    /// routed from `kith` yet.
    // -h/--help belong to kith_settings.py's own usage text, so clap must not answer them.
    #[command(disable_help_flag = true)]
    Settings {
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// Attaches this terminal to an agent's held terminal through the relay (M1-6): raw mode until detach or exit.
    /// The ticket (from `terminal.open`) is one line on stdin. Exit: the engine's code, 75 busy, 0 detached, 76 cut as too slow (attach again), 77 taken over, 78 holder lost, 1 otherwise.
    #[command(hide = true)]
    Attach {
        /// The relay's attach endpoint: a socket path, or a pipe name on Windows.
        #[arg(long)]
        endpoint: std::path::PathBuf,
        /// Read the ticket from the first line of stdin (the only way to give it; never argv).
        #[arg(long)]
        ticket_stdin: bool,
        /// Watch only: no keys are sent and the size never changes.
        #[arg(long)]
        observer: bool,
        /// Take the owner place from a client that has it (an owner ticket only).
        #[arg(long)]
        takeover: bool,
        /// The key that leaves the terminal running: `ctrl-<char>`.
        #[arg(long, env = "KITH_DETACH_KEY", default_value = "ctrl-\\")]
        detach_key: String,
        /// Read keys from the controlling terminal (/dev/tty, CONIN$) instead of stdin, for when stdin is the ticket pipe.
        #[arg(long)]
        tty: bool,
    },
    /// Calls one of the held-terminal methods (`terminal.open`, `terminal.attach`, `terminal.list`) on the running core
    /// daemon's owner socket and prints its JSON answer (M1-7, the bash `kith --held` and `kith attach`). Owner-only by
    /// construction: it speaks the owner socket and nothing else, and refuses any other method. Params are JSON on stdin
    /// (never argv: the launch env is in them). Exit: 0 answered; 3 no daemon answers (nothing ran); 4 the core refused
    /// the call (stderr says why); 5 the connection broke after the call went out (it may have run); 2 usage.
    #[command(hide = true)]
    CoreCall {
        /// `terminal.open`, `terminal.attach` or `terminal.list`.
        method: String,
        /// Read the params (a JSON object) from stdin; the only way to give them.
        #[arg(long)]
        params_stdin: bool,
    },
    /// A non-Claude agent's one-shot over ACP, as `kernel/bin/kith` runs it: the run's prompt, folders and MCP servers come
    /// in `KITH_RUN_PROMPT`, `KITH_RUN_DIRS` and `KITH_RUN_MCP`; `--output json` prints what `claude -p --output-format json`
    /// does; one cost row is written. Exit 78 before anything starts: this engine has no ACP one-shot here.
    EngineRun {
        engine: String,
        #[arg(long)]
        output: Option<String>,
        /// A session this engine gave out before (`<engine>:<id>`); another engine's starts a new one.
        #[arg(long)]
        resume: Option<String>,
        #[arg(long)]
        permission_mode: Option<String>,
        /// The engine's own terminal session (Codex, Hermes), no task: its CLI with the run's flags.
        #[arg(long)]
        interactive: bool,
        #[arg(last = true)]
        task: Vec<String>,
    },
    /// One task on one engine over ACP: the answer on stdout (the task after `--`, or on stdin).
    RunOnce {
        engine: String,
        #[arg(long)]
        model: Option<String>,
        /// The folder the engine works in (default: here).
        #[arg(long)]
        cwd: Option<std::path::PathBuf>,
        /// More folders the engine may work in (repeat it); only an engine that takes them gets them.
        #[arg(long = "add-dir")]
        dirs: Vec<std::path::PathBuf>,
        /// MCP servers for the run: `{"mcpServers": {...}}` as JSON or a file holding it.
        #[arg(long)]
        mcp_config: Option<String>,
        /// Print `{text, stop_reason, usage, cost_usd, session_id}`.
        #[arg(long)]
        json: bool,
        /// Allow the tools the engine asks to use (otherwise it is refused).
        #[arg(long)]
        approve: bool,
        /// Seconds the whole run may take.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
        /// Start this ACP command line instead of the engine's own (tests; also `KITH_RUN_ONCE_ACP_COMMAND`).
        #[arg(long)]
        acp_command: Option<String>,
        #[arg(last = true)]
        task: Vec<String>,
    },
}

/// `kith kernel attach ...`; the exit code is the client's (see `kith-attach`).
// The flags are the command line's own switches.
#[allow(clippy::fn_params_excessive_bools)]
fn run_attach(
    endpoint: &std::path::Path,
    ticket_stdin: bool,
    observer: bool,
    takeover: bool,
    detach_key: &str,
    tty: bool,
) -> i32 {
    use std::io::BufRead;
    let key = match kith_attach::parse_detach_key(detach_key) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    if !ticket_stdin {
        eprintln!("the ticket is read from stdin: pass --ticket-stdin");
        return 2;
    }
    // One line, from the shared stdin buffer: whatever follows stays there for the keys (when stdin is also the keyboard).
    let mut ticket = String::new();
    if std::io::stdin().lock().read_line(&mut ticket).unwrap_or(0) == 0 || ticket.trim().is_empty() {
        eprintln!("no ticket on stdin");
        return 2;
    }
    let opts = kith_attach::Opts {
        ticket: ticket.trim().to_string(),
        role: if observer { kith_attach::Role::Observer } else { kith_attach::Role::Owner },
        takeover,
        detach_key: key,
        tty_input: tty,
    };
    kith_attach::run(endpoint, &opts)
}

/// What `kith kernel delegation ...` can be asked.
#[derive(Subcommand)]
enum DelegationAction {
    /// The caps: `{max_local_hops, max_cross_hops, refused_exit, default_cap_usd}`.
    Limits,
    /// The chain cost cap in dollars (`none` for no cap), as `kith ask --cap` shows it.
    Cap,
    /// The delegation record of ask ID, as the code reads it (an old registration reads as a root ask); exit 1 when
    /// there is none.
    Record { id: String },
    /// Whether the ask running now (this environment's `KITH_ASK_*` variables) may start another ask. Prints the chain, hop and
    /// cross hops its record would get, or the refusal on stderr and exit 4.
    Check {
        /// The ask's id (default: a probe).
        #[arg(long, default_value = "ask-check")]
        id: String,
        /// The ask goes to an agent on another Mac.
        #[arg(long)]
        crossing: bool,
    },
    /// Whether ask ID waits on a card: `true` or `false`.
    Parked { id: String },
}

/// The verbs of `lib/kith_accounts.py` that read, and `kith account list`.
#[derive(Subcommand)]
enum AccountsAction {
    /// The chain for `kith AGENT --backups-json`.
    BackupsJson { agent: String, agent_md: String },
    /// The agent's accounts as one JSON object for `kith AGENT --accounts-json`: its set in order, status, usage, candidates.
    AccountsJson { agent: String, agent_md: String },
    /// The id of the agent's static main account (`kith AGENT`'s start when nothing is out).
    MainId { agent: String, agent_md: String },
    /// A one-shot over `pick`'s candidates: `kith kernel accounts run-chain AGENT AGENT.MD KITH -- ARGS...` runs
    /// `KITH AGENT [--account ID] ARGS...`, moving on at exit 4 or a usage-limit message (which marks the account out).
    RunChain {
        agent: String,
        agent_md: String,
        kith: String,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Shell assignments for a backup chain entry; exit 4 and one line on stderr when it can't run.
    LaunchEnv {
        agent: String,
        entry: String,
        /// The launch is real: note `last_started` for the account.
        #[arg(long)]
        record: bool,
    },
    /// `main_id=ID` plus the assignments of the agent's main account; exit 4 when it can't run.
    MainEnv {
        agent: String,
        agent_md: String,
        /// Start on `pick`'s first candidate (accounts that are out are skipped), not on the static main.
        #[arg(long)]
        state: bool,
        /// The launch is real: note `last_started` for the account.
        #[arg(long)]
        record: bool,
        /// The account a handed-on session was made under: goes first when it is one of the candidates.
        #[arg(long)]
        prefer: Option<String>,
    },
    /// The harness, model and effort a session started with (`{}` when the cost ledger doesn't know it).
    SessionRun {
        sid: String,
        /// Shell assignments for `bin/kith`.
        #[arg(long)]
        sh: bool,
    },
    /// The account id a session was made under (empty when the cost ledger doesn't know it).
    SessionAccount { sid: String },
    /// Each extra account and whether it is logged in (`kith account list`).
    #[command(alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
        /// That agent's order, and where `pick` would start.
        #[arg(long, default_value = "")]
        agent: String,
    },
}

/// `kith kernel accounts <verb>`; the exit code (4 for "can't run", as the Python verbs).
fn print_accounts(kernel: Option<std::path::PathBuf>, action: AccountsAction) -> i32 {
    use kith_kernel::accounts::{self, Ctx, System, sh_line};
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let p = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env);
    let system = System { kernel: kernel.clone() };
    let ctx = Ctx {
        machine: p.machine.clone(),
        agents: p.agents.clone(),
        kernel,
        home: home.clone(),
        claude_config_dir: std::env::var("CLAUDE_CONFIG_DIR").ok(),
        out: &system,
    };
    let result: Result<String, String> = match action {
        AccountsAction::BackupsJson { agent, agent_md } => {
            Ok(accounts::chain(&ctx, &agent, std::path::Path::new(&agent_md)).dumps())
        }
        AccountsAction::AccountsJson { agent, agent_md } => {
            accounts::accounts_json(&ctx, &agent, std::path::Path::new(&agent_md))
        }
        AccountsAction::MainId { agent, agent_md } => {
            Ok(accounts::main_id(&ctx, &agent, Some(std::path::Path::new(&agent_md)), None))
        }
        AccountsAction::RunChain { agent, agent_md, kith, args } => {
            return accounts::chain::run(
                &ctx,
                &agent,
                std::path::Path::new(&agent_md),
                std::path::Path::new(&kith),
                &args,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            );
        }
        AccountsAction::LaunchEnv { agent, entry, record } => accounts::launch_env(&ctx, &agent, &entry, false, record),
        AccountsAction::MainEnv { agent, agent_md, state, record, prefer } => accounts::main_env(
            &ctx,
            &agent,
            std::path::Path::new(&agent_md),
            accounts::MainOpts { state, record, prefer: prefer.as_deref(), harness: None },
        ),
        AccountsAction::SessionRun { sid, sh } => Ok(match (accounts::session_run(&ctx.machine, &sid), sh) {
            (Some(r), true) => r.sh(),
            (Some(r), false) => r.json().dumps(),
            (None, true) => sh_line("", None, None),
            (None, false) => "{}".to_owned(),
        }),
        AccountsAction::SessionAccount { sid } => Ok(accounts::session_account(&ctx.machine, &sid).unwrap_or_default()),
        AccountsAction::List { json, agent } => match accounts::list(&ctx, json, &agent) {
            Ok(text) => {
                print!("{text}");
                return 0;
            }
            Err(e) => {
                // a usage error, as `kith account list` dies with
                eprintln!("kith: {e}");
                return 2;
            }
        },
    };
    match result {
        Ok(out) => {
            println!("{out}");
            0
        }
        Err(e) => {
            eprintln!("kith: {e}");
            4
        }
    }
}

/// `kith kernel account-state <verb>`: `kith account list|pick|out|clear|usage` and the two verbs the Python readers use
/// (`state`, `started`). Exit codes are the Python's: 2 a usage error, 1 a refusal (the core's, or a tombstone).
fn print_account_state(kernel: Option<std::path::PathBuf>, mut args: Vec<String>) -> i32 {
    use kith_kernel::accounts::{self, Ctx, System};
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let p = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env);
    let system = System { kernel: kernel.clone() };
    let ctx = Ctx {
        machine: p.machine.clone(),
        agents: p.agents.clone(),
        kernel,
        home,
        claude_config_dir: std::env::var("CLAUDE_CONFIG_DIR").ok(),
        out: &system,
    };
    let verb = args.remove(0);
    if !accounts::VERBS.contains(&verb.as_str()) {
        eprintln!("kith: unknown command: {verb} (kith account --help)");
        return 2;
    }
    let stdin = || {
        let mut text = String::new();
        let _ = std::io::stdin().read_to_string(&mut text);
        text
    };
    let out = accounts::run_verb(&ctx, &verb, args, &stdin);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    out.code
}

/// `kith kernel account <verb> ...`: `kernel/bin/kith-account`'s words and exit codes.
#[cfg(unix)]
fn print_account(kernel: Option<std::path::PathBuf>, args: Vec<String>) -> i32 {
    use kith_kernel::accounts::{self, Ctx, System};
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let p = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env);
    let system = System { kernel: kernel.clone() };
    let ctx = Ctx {
        machine: p.machine.clone(),
        agents: p.agents.clone(),
        kernel,
        home,
        claude_config_dir: std::env::var("CLAUDE_CONFIG_DIR").ok(),
        out: &system,
    };
    let stdin = || {
        let mut text = String::new();
        let _ = std::io::stdin().read_to_string(&mut text);
        text
    };
    let out = accounts::run_account(&ctx, args, &stdin);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    out.code
}

/// `kith kernel delegation <verb>`; the refusal exits 4 (`REFUSED`), as `kith ask` does.
fn print_delegation(kernel: Option<std::path::PathBuf>, action: DelegationAction) -> i32 {
    use kith_kernel::delegation as d;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let machine = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env).machine;
    match action {
        DelegationAction::Limits => println!("{}", d::limits_json()),
        DelegationAction::Cap => {
            println!("{}", d::chain_cost_cap(&machine).map_or_else(|| "none".to_owned(), d::pct_g));
        }
        DelegationAction::Record { id } => {
            match d::safe_id(&id).then(|| d::read_reg(&d::box_dir(&machine), &id)).flatten() {
                Some(reg) => println!("{}", serde_json::Value::Object(reg)),
                None => return 1,
            }
        }
        DelegationAction::Check { id, crossing } => {
            match d::check(&machine, &kith_kernel::paths::process_env, &id, crossing) {
                Ok(v) => println!("{v}"),
                Err(d::Refusal(why)) => {
                    eprintln!("kith ask: {why}");
                    return d::REFUSED;
                }
            }
        }
        DelegationAction::Parked { id } => println!("{}", d::safe_id(&id) && d::parked(&machine, &id)),
    }
    0
}

/// `kith kernel secrets <verb> ...`: the answers of `kith-auth may` and `kith-auth resolve`, with its exit codes.
/// `kith kernel core-migrate --authority`: the import of auth.json and the Keychain items into the core (exit code).
#[cfg(unix)]
fn core_migrate_authority(p: &kith_kernel::paths::Paths, dry_run: bool, force: bool) -> i32 {
    let home = kith_kernel::paths::process_home();
    let kernel = kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    let ctx = kith_kernel::secrets::Ctx::from_process(&kernel);
    match kith_core::migrate_authority(p, &ctx, kith_core::AuthorityOptions { dry_run, force }) {
        Ok(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(not(unix))]
fn core_migrate_authority(_: &kith_kernel::paths::Paths, _: bool, _: bool) -> i32 {
    eprintln!("the authority import is not available on this operating system yet");
    1
}

/// `kith kernel cutover ...`: the lines of the framework's answer (exit code).
#[cfg(unix)]
fn cutover_verb(p: &kith_kernel::paths::Paths, args: &[String]) -> i32 {
    let home = kith_kernel::paths::process_home();
    let kernel = kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    match kith_core::cutover_outcome(p, &kernel, args) {
        Ok((code, out, err)) => {
            for line in &out {
                println!("{line}");
            }
            for line in &err {
                eprintln!("{line}");
            }
            code
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(not(unix))]
fn cutover_verb(_: &kith_kernel::paths::Paths, _: &[String]) -> i32 {
    eprintln!("the cutover framework is not available on this operating system yet");
    1
}

#[cfg(unix)]
fn print_secrets(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    launch_cmd::install_core();
    let ctx = kith_kernel::secrets::Ctx::from_process(&kernel);
    // No verb is `kith-auth` with no arguments: its usage text and exit 0 (not clap's usage error).
    let (verb, rest) = args.split_first().map_or(("--help", &[][..]), |(v, r)| (v.as_str(), r));
    let out = kith_kernel::secrets::run(&ctx, verb, rest);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

/// `kith kernel cost <verb ...>`: `kith-cost`'s `limit`, `spent` and the apps' `--json` views from the `kith-kernel` crate.
#[cfg(unix)]
fn print_cost(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let paths = kith_kernel::cost::Paths::from_process(&kernel);
    let out = kith_kernel::cost::run(&paths, &kith_kernel::cost::Env::from_process(), args);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

/// `kith kernel permit ARGS...`: what `kith-permit`'s verbs print, with its exit codes. The hooks read their payload from stdin.
fn print_permit(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let env = kith_kernel::permit::Env::from_process();
    if !kith_kernel::permit::is_verb(args) {
        // the stdio MCP server answers line by line, so it writes to the terminal itself
        return kith_kernel::permit::serve_stdio(&env, &kernel);
    }
    let out = kith_kernel::permit::run(&env, &kernel, args, &mut std::io::stdin().lock());
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

#[cfg(unix)]
fn project_id_cmd(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let ctx = kith_kernel::project::Ctx {
        state: kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env).state,
        home,
        cwd: std::env::current_dir().unwrap_or_default(),
        guest: kith_kernel::project::Guest::from_env(|n| std::env::var_os(n)),
    };
    let out = kith_kernel::project::run(&ctx, args);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

#[cfg(unix)]
fn room_ledger_cmd(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let state = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env).state;
    kith_kernel::room_ledger::run(
        &kith_kernel::room_ledger::Ctx::from_process(state),
        args,
        &mut std::io::stdin().lock(),
    )
}

/// `kith kernel people people|invite ARGS...`: what `kith-people` prints, with its exit codes.
#[cfg(unix)]
fn print_people(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let system = kith_kernel::people::System { kernel, home, env: kith_kernel::people::Env::from_process() };
    let out = kith_kernel::people::run(&system, args);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

/// `kith kernel settings ARGS...`: what `kith_settings.py` prints, with its exit codes.
#[cfg(unix)]
fn print_settings(kernel: Option<std::path::PathBuf>, args: &[String]) -> i32 {
    use kith_kernel::accounts::{Ctx, System};
    use std::io::Write as _;
    let home = kith_kernel::paths::process_home();
    let kernel = kernel.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    let p = kith_kernel::paths::paths(&home, &kernel, &kith_kernel::paths::process_env);
    let system = System { kernel: kernel.clone() };
    let ctx = Ctx {
        machine: p.machine.clone(),
        agents: p.agents.clone(),
        kernel,
        home,
        claude_config_dir: std::env::var("CLAUDE_CONFIG_DIR").ok(),
        out: &system,
    };
    let out = kith_kernel::settings::run(&ctx, kith_kernel::settings::Env::from_process(), args);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}

/// The kernel verbs whose modules are Unix-only in kith-kernel, with what to tell a Windows caller. Their ports are
/// windows-owner W5a (secrets, settings, people, cost), W12 (threads, lifecycle) and retire-python P1
/// (launch, pkg, project-id, room-ledger).
#[cfg(not(unix))]
fn unix_only_verb(cmd: &KernelCmd) -> Option<&'static str> {
    Some(match cmd {
        KernelCmd::Secrets { .. } => "kernel secrets (windows-owner W5a)",
        KernelCmd::Account { .. } => "kernel account (windows-owner W5a)",
        KernelCmd::Cost { .. } => "kernel cost (windows-owner W5a)",
        KernelCmd::People { .. } => "kernel people (windows-owner W5a)",
        KernelCmd::Settings { .. } => "kernel settings (windows-owner W5a)",
        KernelCmd::Threads { .. } => "kernel threads (windows-owner W12)",
        KernelCmd::Lifecycle { .. } => "kernel lifecycle (windows-owner W12)",
        KernelCmd::ProjectId { .. } => "kernel project-id (retire-python P1)",
        KernelCmd::RoomLedger { .. } => "kernel room-ledger (retire-python P1)",
        KernelCmd::Pkg { .. } => "kernel pkg (retire-python P1)",
        KernelCmd::SelfEdit { .. } => "kernel self",
        KernelCmd::Steps { .. } => "kernel steps (service steps)",
        KernelCmd::Launch { .. } => "kernel launch (retire-python P1)",
        KernelCmd::LaunchExec { .. } => "kernel launch-exec (retire-python P1)",
        _ => return None,
    })
}

/// `kith kernel launch <piece>`.
// Their Unix-only verbs refuse before reading these fields on Windows.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Subcommand)]
enum LaunchCmd {
    /// The system prompt a run of the agent gets (`kith AGENT --launch-json`'s `system_prompt`). Reads the agent's
    /// folders; writes nothing and checks no access (`kith-auth` does at launch).
    Prompt {
        agent: String,
        /// Whom the run is for (`KITH_PERSON`); the owner when left out.
        #[arg(long)]
        person: Option<String>,
        /// The project the run is in (`-p`). Finding it from the working folder stays with `project-id`.
        #[arg(long)]
        project: Option<String>,
        /// The pinned package folder (default: the agent's live folder).
        #[arg(long)]
        pkg: Option<std::path::PathBuf>,
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        /// The working folder shown in the prompt (default: `$PWD`).
        #[arg(long)]
        cwd: Option<String>,
        /// The date shown in the prompt, `YYYY-MM-DD` (default: today).
        #[arg(long)]
        date: Option<String>,
        /// Print `{"prompt": "..."}`.
        #[arg(long)]
        json: bool,
    },
    /// The settings a run is handed (`kith AGENT --launch-json`'s `settings`, with `permission_mode`, `allowed_tools`,
    /// `add_dirs`, `disable_slash_commands`). Always JSON. Asks `kith-auth resolve` who a person is, as the launch does.
    Settings {
        agent: String,
        /// Whom the run is for (`KITH_PERSON`); the owner when left out.
        #[arg(long)]
        person: Option<String>,
        /// The permission mode the caller asked for (`KITH_PERMISSION_MODE`).
        #[arg(long)]
        mode: Option<String>,
        /// The pinned package folder (default: the agent's live folder).
        #[arg(long)]
        pkg: Option<std::path::PathBuf>,
        /// Pin the package first (`kith-pkg resolve`), as the launch does, and use the snapshot.
        #[arg(long)]
        snapshot: bool,
        /// The kernel folder (default: the one this program finds).
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        /// The project the run is in (`-p`).
        #[arg(long)]
        project: Option<String>,
        /// The working folder (default: `$PWD`).
        #[arg(long)]
        cwd: Option<String>,
        /// The engine (default: agent.md's `harness:`).
        #[arg(long)]
        harness: Option<String>,
        /// The kith program that answers `kith memory hook` (default: `KITH_BIN`, else this program).
        #[arg(long)]
        kith_bin: Option<String>,
        /// A file holding `claude plugin list --json` (default: ask `claude`).
        #[arg(long)]
        plugins_json: Option<std::path::PathBuf>,
        /// The owner at their own terminal: their plugins stay as their settings have them.
        #[arg(long)]
        terminal: bool,
        /// The `apiKeyHelper` of a claude-api backup.
        #[arg(long)]
        api_helper: Option<String>,
        /// The id for the folder of a once-allowed retry (default: a fresh one).
        #[arg(long)]
        once_id: Option<String>,
        /// A file holding the output of `kith-auth resolve` (default: run it).
        #[arg(long)]
        resolve: Option<std::path::PathBuf>,
        /// Print JSON (always).
        #[arg(long)]
        json: bool,
    },
    /// The MCP servers a run is handed (`kith AGENT --launch-json`'s `mcp_servers`): the granted shared services
    /// (`kith-auth mcp-config`, run here) plus the agent's own `mcp.json`. Always JSON.
    Mcp {
        agent: String,
        #[arg(long)]
        person: Option<String>,
        #[arg(long)]
        pkg: Option<std::path::PathBuf>,
        /// Pin the package first (`kith-pkg resolve`), as the launch does, and use the snapshot.
        #[arg(long)]
        snapshot: bool,
        #[arg(long)]
        kernel: Option<std::path::PathBuf>,
        /// A file holding the output of `kith-auth mcp-config` (default: run it).
        #[arg(long)]
        granted: Option<std::path::PathBuf>,
        /// A file holding the output of `kith-auth resolve` (default: run it).
        #[arg(long)]
        resolve: Option<std::path::PathBuf>,
        /// Print JSON (always).
        #[arg(long)]
        json: bool,
    },
    /// `kith kernel launch AGENT --launch-json [flags]`: the whole launch object, as `kith AGENT --launch-json` prints it
    /// (`--kernel DIR` may stand among the flags).
    #[command(external_subcommand)]
    Whole(Vec<String>),
}

/// What `kith kernel launch prompt` was asked.
#[cfg(unix)]
struct LaunchPromptArgs {
    agent: String,
    person: Option<String>,
    project: Option<String>,
    pkg: Option<std::path::PathBuf>,
    kernel: Option<std::path::PathBuf>,
    cwd: Option<String>,
    date: Option<String>,
    json: bool,
}

/// `kith kernel launch prompt`: the prompt a launch assembles, from the `kith-kernel` crate.
#[cfg(unix)]
fn print_launch_prompt(a: LaunchPromptArgs) -> Result<()> {
    use kith_kernel::launch::prompt;
    let run = |prog: &str, args: &[&str]| -> Option<String> {
        let o = std::process::Command::new(prog).args(args).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let agent = a.agent.as_str();
    let home = kith_kernel::paths::process_home();
    let (p, kernel_dir) = match a.kernel {
        Some(k) => (kith_kernel::paths::paths(&home, &k, &kith_kernel::paths::process_env), k),
        None => (
            kernel::folders(&home),
            kernel::current_kernel().ok_or_else(|| anyhow::anyhow!("kith: can't find the kernel folder (--kernel)"))?,
        ),
    };
    let src_pkg = prompt::agent_dir(&p, &kernel_dir, agent)
        .ok_or_else(|| anyhow::anyhow!("kith: no agent named \"{agent}\"."))?;
    let auth_file = kith_kernel::paths::process_env("KITH_AUTH")
        .filter(|f| !f.is_empty())
        .map_or_else(|| p.secrets.join("auth.json"), std::path::PathBuf::from);
    let auth = std::fs::read_to_string(auth_file).ok().and_then(|t| serde_json::from_str(&t).ok());
    let name = kith_kernel::paths::process_env(prompt::PERSON_NAME_ENV);
    let who = prompt::Who::resolve(auth.as_ref(), a.person.as_deref(), name.as_deref());
    let registry = prompt::Registry::load(&p.state).map_err(|e| anyhow::anyhow!(e))?;
    let ctmp_note = if who.owner {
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
        let machine = kith_kernel::paths::realpath(&p.machine);
        if prompt::guest_tmp(&machine, &who.id, uid, &hash).is_some() {
            String::new()
        } else {
            prompt::ctmp_note(&p.machine, &who.id)
        }
    };
    let cwd = a
        .cwd
        .or_else(|| std::env::var("PWD").ok().filter(|d| !d.is_empty()))
        .or_else(|| std::env::current_dir().ok().map(|d| d.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let date = a.date.or_else(|| run("date", &["+%F"])).unwrap_or_default();
    let input = prompt::Input {
        agent,
        paths: &p,
        kernel: &kernel_dir,
        src_pkg: &src_pkg,
        pkg: a.pkg.as_deref().unwrap_or(&src_pkg),
        who: &who,
        project: a.project.as_deref().unwrap_or(""),
        registry: &registry,
        cwd: &cwd,
        date: &date,
        ctmp_note: &ctmp_note,
        user_home: &home,
        env: &kith_kernel::paths::process_env,
    };
    let text = prompt::build(&input).map_err(|e| anyhow::anyhow!(e))?;
    if a.json {
        println!("{}", json!({ "prompt": text }));
    } else {
        println!("{text}");
    }
    Ok(())
}

/// `kith engines <action> <id>`: print the command, never run it.
#[derive(Subcommand)]
enum EnginesAction {
    /// The command that installs the engine on this platform.
    Install { id: String },
    /// The command that signs in to the engine.
    Login { id: String },
    /// How to start the engine for a run (`kith <agent> --launch-json` copies it): its ACP program, role prompt delivery,
    /// whether it serves guests. Always JSON.
    Launch { id: String },
}

/// `kith engines`: the kernel crate's table with this computer's PATH.
fn print_engines(json: bool, action: Option<EnginesAction>) -> Result<()> {
    use kith_kernel::engines;
    let which = |bin: &str| backends::which(bin);
    let Some(action) = action else {
        println!(
            "{}",
            if json { engines::list_json(&which) } else { engines::list_text(&which).trim_end().to_owned() }
        );
        return Ok(());
    };
    let (EnginesAction::Install { id } | EnginesAction::Login { id } | EnginesAction::Launch { id }) = &action;
    let engine = engines::find(id).ok_or_else(|| anyhow::anyhow!("no engine called {id} (kith engines lists them)"))?;
    let line = match action {
        EnginesAction::Install { .. } => engines::install_text(engine, cfg!(unix)),
        EnginesAction::Login { .. } => engines::login_text(engine, &which),
        EnginesAction::Launch { .. } => Ok(engines::launch_spec(engine, &which).to_string()),
    };
    println!("{}", line.map_err(|e| anyhow::anyhow!(e))?);
    Ok(())
}

/// Runs a verb the Rust core already answers inside an embedded kith-core (its lock, its checks, a new generation); the
/// verb runs bare when no core opens here (a daemon holds the lock, or this is a first setup). M0b replaces this with
/// a call through the method table.
fn through_core<T>(verb: impl FnOnce() -> T) -> T {
    // The verb asks the core itself (accounts, once moved): an embedded core held here would refuse it.
    if kith_kernel::accounts::store().is_some() {
        return verb();
    }
    let p = kernel::folders(&kith_kernel::paths::process_home());
    kith_core::stateless_through_core(&p, verb).0
}

/// `kith paths`: the folders by the `kith-kernel` crate's rules, in the form `kith_paths.py` prints.
fn print_paths(json: bool, sh: bool, kernel: Option<&std::path::Path>) {
    let home = kith_kernel::paths::process_home();
    let p = match kernel {
        Some(k) => kith_kernel::paths::paths(&home, k, &kith_kernel::paths::process_env),
        None => kernel::folders(&home),
    };
    print!(
        "{}",
        if json {
            format!("{}\n", p.json())
        } else if sh {
            p.sh()
        } else {
            p.text()
        }
    );
}

#[tokio::main]
async fn main() -> Result<()> {
    // Two crypto backends reach rustls (reqwest pulls aws-lc-rs, the guest crate and ureq pull ring), so rustls can't
    // pick one by itself and every TLS client without an explicit provider panics (the Discord gateway did, 0.1.1).
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    agent::acp::init();
    let args: Vec<_> = std::env::args_os().collect();
    let cli = match kernel::route(&args) {
        kernel::Route::Host(a) => {
            // Decided before anything else: the supervisor takes no lock and opens nothing, it only runs the host.
            if supervise::wanted(&args) {
                std::process::exit(supervise::run(&args).await);
            }
            // The daemon answers first when one runs and the table says the core serves the verb; otherwise clap and the
            // embedded verbs below do exactly what they did before.
            if let Some(code) = core_front::try_cli(&a) {
                std::process::exit(code);
            }
            Cli::parse_from(a)
        }
        kernel::Route::Kernel(a) => return Err(kernel::exec_kernel(&a)),
        kernel::Route::Version => {
            println!("kith {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
    };
    match cli.cmd.unwrap_or(Sub::Serve { port: service::DEFAULT_PORT, bind: "0.0.0.0".into(), supervise: false }) {
        // `wanted()` takes the flag before clap; reaching here with it set would run the host unsupervised.
        Sub::Serve { supervise: true, .. } => anyhow::bail!("--supervise reached the host unhandled"),
        Sub::Serve { port, bind, supervise: false } => serve(&bind, port).await,
        Sub::Logs { since, person, room, bot, run, level, module, grep, summary, json, limit } => {
            let level = level
                .map(|l| logs_cmd::rank(&l).with_context(|| format!("--level {l:?}: use error, warn, info or debug")))
                .transpose()?;
            let since = since.map(|s| logs_cmd::parse_since(&s, chrono::Utc::now())).transpose()?;
            let filter = logs_cmd::Filter { since, person, room, bot, run, level, module, grep };
            let (data, _) = service::reach(service::DEFAULT_PORT, Use::Files).map_err(service::no_host)?;
            logs_cmd::run(&data, &logs_cmd::Request { filter, summary, json, limit })
        }
        Sub::Shoot { html, out } => std::process::exit(feed::shot::cli(&html, &out)),
        Sub::Pair { port, json } => pair(port, json).await,
        Sub::Info { port, json } => info(port, json).await,
        Sub::Devices { port, action } => match action.unwrap_or(DevicesAction::List) {
            DevicesAction::List => {
                let v = local_call(port, "devices", json!({})).await?;
                for d in v["devices"].as_array().into_iter().flatten() {
                    println!(
                        "{}  {} ({}, {}){}",
                        d["key"].as_str().unwrap_or_default(),
                        d["name"].as_str().unwrap_or_default(),
                        d["platform"].as_str().unwrap_or_default(),
                        d["source"].as_str().unwrap_or_default(),
                        if d["connected"] == true { "  connected" } else { "" }
                    );
                }
                Ok(())
            }
            DevicesAction::Revoke { key } => {
                local_call(port, "revokeDevice", json!({"key": key})).await?;
                println!("Revoked.");
                Ok(())
            }
        },
        Sub::Access { port, action } => access(port, action.unwrap_or(AccessAction::List)).await,
        Sub::Link { port, computer, accept, deny } => match (accept, deny) {
            (Some(code), _) => answer_link(port, computer, LinkAnswer::Accept(code)).await,
            (None, true) => answer_link(port, computer, LinkAnswer::Deny).await,
            (None, false) => match computer {
                Some(c) => link(port, &c).await,
                None => links(port).await,
            },
        },
        Sub::Unlink { port, computer } => {
            local_call(port, "unlinkComputer", json!({ "computerId": computer })).await?;
            println!("Unpaired.");
            Ok(())
        }
        Sub::Cloud { port, enable, disable, approval, confirm_owner } => {
            if let Some(approval) = approval {
                local_call(port, "setApproval", json!({ "approval": approval })).await?;
            }
            if confirm_owner {
                confirm_owner_here(port).await?;
            }
            let status = if enable || disable {
                local_call(port, "setCloud", json!({"enabled": !disable})).await?
            } else {
                local_call(port, "cloudStatus", json!({})).await?
            };
            let text = |k: &str| status[k].as_str().unwrap_or("-").to_owned();
            let owner = status["owner"]["email"].as_str().or(status["owner"]["userId"].as_str()).unwrap_or("none");
            println!(
                "enabled:    {}\nurl:        {}\nregistered: {}\nconnected:  {}\naccount:    {owner}\napproval:   {}\nlast error: {}",
                status["enabled"],
                text("url"),
                status["registered"],
                status["connected"],
                text("approval"),
                text("lastError"),
            );
            if let Some((_, says)) = owner_to_confirm(&status) {
                println!("{says} Confirm at this terminal: kith-serve cloud --confirm-owner");
            }
            Ok(())
        }
        Sub::Install { port } => {
            // Before the store and the status line below: a refused install changes nothing.
            service::may_install_job()?;
            service::guard()?;
            open_store()?;
            // Windows: the shell Claude Code runs status lines in varies (Git Bash, PowerShell), so
            // the line stays the user's; usage still comes from `claude -p /usage` and ACP.
            if cfg!(unix)
                && let Some(home) = dirs::home_dir()
            {
                // Wrap only from the stable installed binary; cargo target paths would leave a
                // dangling wrapper, so they only repair one.
                let host = service::current_exe().ok().filter(|exe| update::is_standalone(exe));
                match service::ensure_statusline(&home.join(".claude/settings.json"), host.as_deref()) {
                    Ok(true) => {
                        println!("Claude Code's status line settings updated (your own status line still shows).");
                    }
                    Ok(false) => {}
                    Err(e) => eprintln!("Couldn't set Claude Code's status line: {e}"),
                }
            }
            service::install(port)?;
            println!("Kith host installed and started on port {port}. Run `kith-serve pair` to connect your phone.");
            Ok(())
        }
        Sub::Compat => {
            println!(
                "{}",
                serde_json::json!({"version": env!("CARGO_PKG_VERSION"), "protocol": compat::PROTOCOL, "minProtocol": compat::MIN_PROTOCOL, "cli": kernel::current_cli().json()})
            );
            Ok(())
        }
        Sub::Update { check, status, auto, force, skip_app_check, port, json, worker } => {
            // The update worker and automatic updates are the host's own: only what a person types is asked.
            if !worker {
                if auto.is_none() && !status && !check {
                    service::may_install_job()?;
                } else {
                    service::reach_own(port).map_err(service::no_host)?;
                }
            }
            let status = if let Some(auto) = auto {
                update::set_automatic(auto == "on")?
            } else if status {
                update::status()?
            } else if check {
                update::check().await?
            } else if !worker && service::installed() {
                tokio::task::spawn_blocking(move || update::spawn_worker(port, force, skip_app_check)).await??;
                update::status()?
            } else {
                update::apply(port, force, skip_app_check, worker).await?
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!(
                    "Host {} · {}",
                    status["currentVersion"].as_str().unwrap_or("unknown"),
                    status["state"]["phase"].as_str().unwrap_or("ready")
                );
                println!("Automatic updates: {}", if status["automatic"] == true { "on" } else { "off" });
                if let Some(version) = status["state"]["availableVersion"].as_str() {
                    println!("Available version: {version}");
                }
                if let Some(required) = status["state"]["requiredProtocol"].as_u64() {
                    println!(
                        "Waiting for the iPhones: this release serves apps on protocol {required} and up. \
                         Update the iPhone app, then `kith-serve update --skip-app-check`"
                    );
                }
                if let Some(error) = status["state"]["error"].as_str() {
                    println!("Last error: {error}");
                }
            }
            Ok(())
        }
        Sub::Stop => {
            service::may_touch_job()?;
            tokio::task::spawn_blocking(service::stop).await??;
            println!("Kith host stopped.");
            Ok(())
        }
        Sub::Uninstall => {
            service::may_touch_job()?;
            service::uninstall()?;
            if let Some(home) = dirs::home_dir()
                && let Err(e) = service::restore_statusline(&home.join(".claude/settings.json"))
            {
                eprintln!("Couldn't restore Claude Code's status line: {e:#}");
            }
            println!("Kith host service removed. Data is kept in {}", service::data_dir().display());
            Ok(())
        }
        Sub::Status { port } => {
            // Not `Use::Socket`: a host that is down is still this run's to report on.
            let (data, knock) = service::reach(port, Use::Files).map_err(service::no_host)?;
            let running = healthy(knock).await;
            println!(
                "installed: {}\nrunning:   {running}\nport:      {}\ndata:      {}",
                service::installed(),
                port_text(knock),
                data.display()
            );
            Ok(())
        }
        Sub::SampleCards { port } => {
            let got = local_call(port, "sampleCards", json!({})).await?;
            println!(
                "Posted {} sample cards to the Samples chat. Its approval cards show under Needs you until you delete the chat.",
                got["cards"]
            );
            Ok(())
        }
        Sub::Memory { cmd } => std::process::exit(hqmem::run(cmd)?),
        Sub::Paths { json, sh, kernel } => {
            through_core(|| print_paths(json, sh, kernel.as_deref()));
            Ok(())
        }
        Sub::Kernel { cmd } => {
            if let KernelCmd::RunOnce {
                engine,
                model,
                cwd,
                dirs,
                mcp_config,
                json,
                approve,
                timeout,
                acp_command,
                task,
            } = cmd
            {
                let args =
                    runonce::Args { engine, model, cwd, dirs, mcp_config, json, approve, timeout, acp_command, task };
                std::process::exit(runonce::run(args).await?);
            }
            if let KernelCmd::EngineRun { engine, output, resume, permission_mode, interactive, task } = cmd {
                let args = engine_run::Args {
                    engine,
                    json: output.as_deref() == Some("json"),
                    resume,
                    permission_mode,
                    interactive,
                    task,
                };
                std::process::exit(engine_run::run(args).await?);
            }
            if let KernelCmd::CoreCall { method, params_stdin } = cmd {
                std::process::exit(core_front::core_call(&method, params_stdin));
            }
            if let KernelCmd::Attach { endpoint, ticket_stdin, observer, takeover, detach_key, tty } = cmd {
                std::process::exit(run_attach(&endpoint, ticket_stdin, observer, takeover, &detach_key, tty));
            }
            if let KernelCmd::Readfence { args } = &cmd {
                // Before the account store, the core and its log: the hook runs on every file tool call of a guest run.
                use std::io::{Read as _, Write as _};
                if args.len() == 1 && args[0] == "--help" {
                    println!("usage: kith kernel readfence --root DIR ... < hook.json");
                    std::process::exit(0);
                }
                let mut stdin = Vec::new();
                let read = std::io::stdin().read_to_end(&mut stdin);
                let ctx = kith_kernel::readfence::Ctx::from_process();
                let out = if read.is_ok() {
                    kith_kernel::readfence::run(&ctx, args, &stdin)
                } else {
                    kith_kernel::readfence::run(&ctx, args, b"")
                };
                print!("{out}");
                let _ = std::io::stdout().flush();
                std::process::exit(0);
            }
            if let KernelCmd::Toolfence { args } = &cmd {
                // Before the account store and the core, like the read fence: it runs on every tool call of a guest run.
                use std::io::{Read as _, Write as _};
                if args.len() == 1 && args[0] == "--help" {
                    println!("usage: kith kernel toolfence < hook.json");
                    std::process::exit(0);
                }
                let mut stdin = Vec::new();
                if std::io::stdin().read_to_end(&mut stdin).is_err() {
                    stdin.clear();
                }
                print!("{}", kith_kernel::toolfence::run(&stdin));
                let _ = std::io::stdout().flush();
                std::process::exit(0);
            }
            // Every kernel verb's notes (the accounts state, the settings migration) reach core.log, also the ones that
            // exit before `through_core`.
            kith_core::route_kernel_notes(&kernel::folders(&kith_kernel::paths::process_home()));
            if let KernelCmd::CoreMigrate { authority, dry_run, force } = cmd {
                let p = kernel::folders(&kith_kernel::paths::process_home());
                // A dry run writes nothing, so it does not migrate the schema either.
                if !dry_run {
                    match kith_core::migrate(&p) {
                        Ok(m) => println!("the core is at schema {}", m.to),
                        Err(e) => {
                            eprintln!("{e}");
                            std::process::exit(1);
                        }
                    }
                }
                if authority {
                    std::process::exit(core_migrate_authority(&p, dry_run, force));
                }
                return Ok(());
            }
            if let KernelCmd::Cutover { args } = cmd {
                std::process::exit(cutover_verb(&kernel::folders(&kith_kernel::paths::process_home()), &args));
            }
            if matches!(cmd, KernelCmd::CoreDaemon) {
                std::process::exit(core_front::run_foreground());
            }
            if let KernelCmd::CoreStatus { json } = cmd {
                core_front::print_status(json);
                return Ok(());
            }
            // Once `kith migrate step accounts` moved the state to the core, every verb that reads or writes it (the accounts
            // verbs, the launch) does so through the core. Not the verbs that hold the core themselves.
            if !matches!(
                cmd,
                KernelCmd::Cutover { .. }
                    | KernelCmd::CoreMigrate { .. }
                    | KernelCmd::CoreDaemon
                    | KernelCmd::CoreStatus { .. }
            ) {
                account_store::install(&kernel::folders(&kith_kernel::paths::process_home()));
            }
            if let KernelCmd::AccountState { kernel, args } = cmd {
                std::process::exit(print_account_state(kernel, args));
            }
            #[cfg(unix)]
            if let KernelCmd::Account { kernel, args } = cmd {
                std::process::exit(print_account(kernel, args));
            }
            #[cfg(unix)]
            if let KernelCmd::Secrets { kernel, args } = cmd {
                std::process::exit(print_secrets(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::Cost { kernel, args } = cmd {
                std::process::exit(print_cost(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::People { kernel, args } = cmd {
                std::process::exit(print_people(kernel, &args));
            }
            if let KernelCmd::Accounts { kernel, action } = cmd {
                std::process::exit(print_accounts(kernel, action));
            }
            if let KernelCmd::Delegation { kernel, action } = cmd {
                std::process::exit(print_delegation(kernel, action));
            }
            // The verbs below are the kernel's Unix-only modules; each answers by name here until its port (windows-owner
            // W5a/W5b/W12, retire-python P1) lands, never as a silent no-op (WI1).
            #[cfg(not(unix))]
            if let Some(what) = unix_only_verb(&cmd) {
                eprintln!("kith: not on Windows yet: {what}");
                std::process::exit(1);
            }
            #[cfg(unix)]
            if let KernelCmd::Threads { kernel, args } = cmd {
                std::process::exit(threads_cmd::run(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::Lifecycle { kernel, args } = cmd {
                std::process::exit(lifecycle_cmd::run(kernel, &args));
            }
            if let KernelCmd::Wake { args } = cmd {
                std::process::exit(wake_cmd::main(&args));
            }
            if let KernelCmd::Rename { args } = cmd {
                std::process::exit(rename_cmd::main(&args));
            }
            if let KernelCmd::Page { args } = cmd {
                std::process::exit(page_cmd::main(&args));
            }
            if let KernelCmd::Kind { args } = cmd {
                let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
                std::process::exit(kith_kernel::kind_cli::run(&args, &mut out, &mut err));
            }
            if let KernelCmd::Ask { kernel, args } = cmd {
                std::process::exit(ask_cmd::main(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::ProjectId { kernel, args } = cmd {
                std::process::exit(project_id_cmd(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::RoomLedger { kernel, args } = cmd {
                std::process::exit(room_ledger_cmd(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::Pkg { kernel, args } = cmd {
                std::process::exit(pkg_cmd::run(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::SelfEdit { kernel, args } = cmd {
                std::process::exit(pkg_cmd::run_self(kernel, &args));
            }
            #[cfg(unix)]
            if let KernelCmd::Steps { kernel, args } = cmd {
                std::process::exit(steps_cmd::run(kernel, &args));
            }
            if let KernelCmd::Permit { kernel, args } = cmd {
                std::process::exit(print_permit(kernel, &args));
            }
            // The launch asks the core itself (who the run is for, once authority is the core's), so it must not run inside an
            // embedded core held here: that call would find the lock taken by its own process.
            #[cfg(unix)]
            if let KernelCmd::LaunchExec { args } = cmd {
                std::process::exit(launch_cmd::run_exec(&args));
            }
            #[cfg(unix)]
            if let KernelCmd::Launch { what: LaunchCmd::Whole(args) } = cmd {
                std::process::exit(launch_cmd::print_whole(&args));
            }
            #[cfg(unix)]
            if let KernelCmd::Launch {
                what: LaunchCmd::Mcp { agent, person, pkg, snapshot, kernel, granted, resolve, json: _ },
            } = cmd
            {
                launch_cmd::print_mcp(&launch_cmd::Args {
                    agent,
                    person,
                    pkg,
                    snapshot,
                    kernel,
                    resolve,
                    granted,
                    ..launch_cmd::Args::default()
                })?;
                return Ok(());
            }
            through_core(|| -> Result<()> {
                match cmd {
                    KernelCmd::Version => println!("{}", kith_kernel::version_json_with(kith_core::version_extras())),
                    KernelCmd::Paths { json, sh, kernel } => print_paths(json, sh, kernel.as_deref()),
                    KernelCmd::Engines { json, action } => print_engines(json, action)?,
                    #[cfg(unix)]
                    KernelCmd::Launch {
                        what: LaunchCmd::Prompt { agent, person, project, pkg, kernel, cwd, date, json },
                    } => {
                        print_launch_prompt(LaunchPromptArgs { agent, person, project, pkg, kernel, cwd, date, json })?;
                    }
                    #[cfg(unix)]
                    KernelCmd::Launch {
                        what:
                            LaunchCmd::Settings {
                                agent,
                                person,
                                mode,
                                pkg,
                                snapshot,
                                kernel,
                                project,
                                cwd,
                                harness,
                                kith_bin,
                                plugins_json,
                                terminal,
                                api_helper,
                                once_id,
                                resolve,
                                json: _,
                            },
                    } => launch_cmd::print_settings(&launch_cmd::Args {
                        agent,
                        person,
                        mode,
                        pkg,
                        snapshot,
                        kernel,
                        project,
                        cwd,
                        harness,
                        kith_bin,
                        plugins_json,
                        terminal,
                        api_helper,
                        once_id,
                        resolve,
                        granted: None,
                    })?,
                    #[cfg(unix)]
                    KernelCmd::Settings { kernel, args } => std::process::exit(print_settings(kernel, &args)),
                    #[cfg(not(unix))]
                    KernelCmd::Launch { what: LaunchCmd::Prompt { .. } | LaunchCmd::Settings { .. } }
                    | KernelCmd::Settings { .. } => unreachable!("refused above"),
                    KernelCmd::RunOnce { .. }
                    | KernelCmd::EngineRun { .. }
                    | KernelCmd::Attach { .. }
                    | KernelCmd::CoreCall { .. }
                    | KernelCmd::Accounts { .. }
                    | KernelCmd::Cost { .. }
                    | KernelCmd::People { .. }
                    | KernelCmd::Delegation { .. }
                    | KernelCmd::Threads { .. }
                    | KernelCmd::Lifecycle { .. }
                    | KernelCmd::Wake { .. }
                    | KernelCmd::Rename { .. }
                    | KernelCmd::Kind { .. }
                    | KernelCmd::Page { .. }
                    | KernelCmd::Ask { .. }
                    | KernelCmd::ProjectId { .. }
                    | KernelCmd::RoomLedger { .. }
                    | KernelCmd::Pkg { .. }
                    | KernelCmd::SelfEdit { .. }
                    | KernelCmd::Steps { .. }
                    | KernelCmd::Readfence { .. }
                    | KernelCmd::Toolfence { .. }
                    | KernelCmd::Permit { .. }
                    | KernelCmd::AccountState { .. }
                    | KernelCmd::Account { .. }
                    | KernelCmd::Secrets { .. }
                    | KernelCmd::LaunchExec { .. }
                    | KernelCmd::Launch { what: LaunchCmd::Whole(_) | LaunchCmd::Mcp { .. } }
                    | KernelCmd::CoreMigrate { .. }
                    | KernelCmd::Cutover { .. }
                    | KernelCmd::CoreDaemon
                    | KernelCmd::CoreStatus { .. } => {
                        unreachable!("handled above")
                    }
                }
                Ok(())
            })
        }
        Sub::Node => agent::node::add().await,
        Sub::Npm { args } => std::process::exit(agent::node::npm(&args).await?),
        Sub::Statusline { port, wrapped } => {
            statusline(port, wrapped.join(" ")).await;
            Ok(())
        }
        Sub::ResetToken => {
            service::reach_own(service::DEFAULT_PORT).map_err(service::no_host)?;
            let (store, _, _) = open_store()?;
            rotate_token(&store)?;
            println!("Token rotated. Restart the host so local helpers pick it up.");
            Ok(())
        }
        Sub::Mcp { server: McpServer::Files { bot, port, send_only } } => {
            mcp::serve(bot, port, mcp::Server::Files { send_only }).await
        }
        Sub::Mcp { server: McpServer::Local { connector, port } } => mcp::serve_local(connector, port).await,
        Sub::Mcp { server: McpServer::Composio { connector, port } } => mcp::serve_composio(connector, port).await,
        Sub::Mcp { server: McpServer::Remote { connector, header_env, header_env_optional, port } } => {
            mcp::serve_remote(connector, port, &header_env, &header_env_optional).await
        }
        Sub::Tui { url, token, port, budget } => {
            if let Some(budget) = budget {
                let _ = tui::GROUP_BUDGET.set(budget);
            }
            // With both given the person has named the host; else the token or the address is this run's own host's.
            let port = if url.is_none() || token.is_none() {
                let knock = service::reach_own(port).map_err(service::no_host)?.1;
                if url.is_none() && knock == 0 {
                    anyhow::bail!("No port for this run's host: name it with --port");
                }
                knock
            } else {
                port
            };
            tui::run(url.unwrap_or_else(|| format!("http://127.0.0.1:{port}")), token).await
        }
    }
}

/// launchd appends to `host.log` forever. The service already holds it open as
/// stdout (append mode), so truncate in place rather than rotating.
fn cap_log() {
    let log = service::data_dir().join("host.log");
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > 10 * 1024 * 1024)
        && let Ok(f) = std::fs::OpenOptions::new().write(true).open(&log)
    {
        let _ = f.set_len(0);
    }
}

/// Info and up from this program's own modules. Cargo builds the same source as `kith` and as `kith-serve`, so the
/// target prefix is whichever crate this is, never a fixed name.
fn default_log_filter() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::new(concat!(env!("CARGO_CRATE_NAME"), "=info"))
}

async fn serve(bind: &str, port: u16) -> Result<()> {
    // The start-up phases are timed before the log exists, then logged once: a slow start says where it spent its time.
    let started = std::time::Instant::now();
    let _instance_lock = watchdog::blocking("host-lock", || service::lock_host_within(service::LOCK_WAIT)).await??;
    let locked = started.elapsed();
    watchdog::blocking("binary-identity", service::capture_binary_identity).await??;
    let identified = started.elapsed().saturating_sub(locked);
    // Before the port opens: a client that finds the port without this endpoint takes the host for an older one.
    let local = api::local::bind(&service::data_dir());
    let listener =
        tokio::net::TcpListener::bind((bind, port)).await.with_context(|| format!("binding {bind}:{port}"))?;
    cap_log();
    // host.log (text, for people) and host.jsonl (for `kith logs` and agents): the same events through one filter.
    let json = jsonlog::open(&service::data_dir());
    let json_missing = json.is_none();
    {
        use tracing_subscriber::util::SubscriberInitExt;
        jsonlog::subscriber(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| default_log_filter()),
            std::io::stdout,
            json,
        )
        .init();
    }
    if json_missing {
        tracing::warn!("host.jsonl could not be opened: `kith logs` has nothing to read until it can");
    }
    tracing::info!(
        lock_ms = locked.as_millis(),
        binary_identity_ms = identified.as_millis(),
        "start-up: the host lock and the binary's identity"
    );
    let local = match local {
        Ok(endpoint) => Some(std::sync::Arc::new(endpoint)),
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "local endpoint not started: owner tools cannot reach this host"
            );
            None
        }
    };
    let (store, host_id, token) = open_store()?;
    write_token_file(&token)?;
    let identity = identity::Identity::load_or_create(&service::data_dir())?;
    tokio::task::spawn_blocking(backends::hydrate_path).await?;
    // Before any run starts, so a guest's first run already gets its token.
    runauth::start();
    let hub = hub::Hub::new(store, host_id, identity, token, port);
    hub.start()?;
    runauth::attach(&hub);
    // The projects topics are named after, known before the first owner turn.
    tokio::spawn(agent::project::prime());
    // The slow reads of the You page, once the start has settled: one after the other, so they don't fight for the cores.
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        limits::warm().await;
        api::warm_accounts().await;
    });
    {
        let hub = hub.clone();
        tokio::task::spawn_blocking(move || market::mirror::start(&hub.store));
    }
    market::backfill::start(&hub);
    market::migrate::start(&hub);
    cards::start(&hub);
    background::start(&hub);
    watchdog::start();
    // The core's daemon front: the owner socket for the CLI and the link to the holder. It starts on its own thread,
    // never delays this startup, and a core that will not start is a line in the core log, not an error here.
    // M3-10f: off unless KITH_HOST_CORE_CLAIMS=1. On, the session claims, the terminal take-over and the host's turn claims go
    // through the core's `hostclaim.*` rows instead of the claim files.
    if terminal::core_claims::flag_on() {
        terminal::core_claims::enable(&terminal::Env::default().state, core_front::process_folders());
        tracing::info!("session claims go through the core (KITH_HOST_CORE_CLAIMS=1)");
    }
    let core_front = core_front::start_beside_host();
    // `KITH_CORE_AUTHORITY=1` is honoured only while the core's gate says so (M2-18a).
    api::authority::start_gate();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        bind,
        port,
        start_up_ms = started.elapsed().as_millis(),
        "kith-serve listening"
    );
    // Peer addresses: some settings may only be changed from this computer.
    let router = api::router(hub.clone());
    if let Some(endpoint) = &local {
        api::local::serve(endpoint.clone(), router.clone());
    }
    let app = router.into_make_service_with_connect_info::<std::net::SocketAddr>();
    // SSE/WebSocket clients can stay connected forever. Stop agents immediately
    // on the signal instead of waiting for those connections to finish.
    let server = axum::serve(listener, app).into_future();
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => result?,
        () = shutdown_signal() => {},
    }
    service::mark_exiting();
    if let Some(endpoint) = &local {
        endpoint.close();
    }
    hub.shutdown().await;
    agent::acp::stopped().await;
    analytics::flush_before_exit(&hub).await;
    drop(core_front);
    tracing::info!("kith-serve stopped");
    Ok(())
}

/// Resolves on Ctrl-C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "can't listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(error) => {
                tracing::warn!(%error, "can't listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    // Console close and system shutdown stand in for SIGTERM, and so does the named stop event `kith serve stop` and the
    // tests signal (windows-owner W11, D5).
    #[cfg(windows)]
    let term = async {
        use tokio::signal::windows;
        let (mut close, mut shutdown) = match (windows::ctrl_close(), windows::ctrl_shutdown()) {
            (Ok(c), Ok(s)) => (c, s),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(%error, "can't listen for console close or shutdown");
                std::future::pending::<()>().await;
                return;
            }
        };
        let stop_event = kith_winsys::event::stop_event_name(&service::data_dir());
        tokio::select! {
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
            () = stop_event_signalled(&stop_event) => {}
        }
    };
    #[cfg(not(any(unix, windows)))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
}

/// Resolves when the named stop event is signalled. Makes the event and clears it first: a host started after a stop must
/// not leave at once because the last one's event was still held open by whoever signalled it. The wait is a blocking
/// call of at most a quarter second at a time, so it never holds the runtime or a thread for good.
#[cfg(windows)]
async fn stop_event_signalled(name: &str) {
    let event = match kith_winsys::event::StopEvent::create(name) {
        Ok(event) => std::sync::Arc::new(event),
        Err(error) => {
            tracing::warn!(%error, "can't make the stop event");
            return std::future::pending().await;
        }
    };
    if let Err(error) = event.reset() {
        tracing::warn!(%error, "can't clear the stop event");
    }
    loop {
        let waiting = event.clone();
        match tokio::task::spawn_blocking(move || waiting.wait(Duration::from_millis(250))).await {
            Ok(Ok(true)) => return,
            Ok(Ok(false)) => {}
            _ => return std::future::pending().await,
        }
    }
}

/// What `cloudStatus` waits on a person here to confirm: the account to type (`none`: no owner) and what to tell them.
fn owner_to_confirm(status: &serde_json::Value) -> Option<(String, String)> {
    let named = |o: &serde_json::Value| match (o["userId"].as_str(), o["email"].as_str()) {
        (Some(id), Some(email)) => format!("{email} ({id})"),
        (id, _) => id.unwrap_or("none").to_owned(),
    };
    let change = &status["ownerChange"];
    if change.is_object() {
        let to = &change["owner"];
        let says = match to["userId"].as_str() {
            None => "has left its account".to_owned(),
            Some(_) => format!("now belongs to {}", named(to)),
        };
        let account = to["userId"].as_str().unwrap_or("none").to_owned();
        return Some((
            account,
            format!(
                "owner change: the cloud says this computer {says}. Nothing that depends on the owner is applied \
                 until it is confirmed on this computer."
            ),
        ));
    }
    let owner = &status["owner"];
    let account = owner["userId"].as_str().filter(|_| status["ownerFromCloud"] == true)?.to_owned();
    let says = format!(
        "owner set from the cloud: this computer knew no account of its own when it took {} as its owner.",
        named(owner)
    );
    Some((account, says))
}

/// `kith-serve cloud --confirm-owner`: only a person typing at a terminal confirms who owns this computer.
async fn confirm_owner_here(port: u16) -> Result<()> {
    use std::io::IsTerminal;
    remote::owner::require_terminal(std::io::stdin().is_terminal())?;
    let status = local_call(port, "cloudStatus", json!({})).await?;
    let Some((account, says)) = owner_to_confirm(&status) else {
        anyhow::bail!("There is no owner change to confirm on this computer.");
    };
    println!("{says}");
    remote::owner::typed_confirmation(&account, &mut std::io::stdin().lock(), &mut std::io::stdout())?;
    let user_id = (account != "none").then_some(account);
    local_call(port, "confirmOwner", json!({ "userId": user_id })).await?;
    println!("Confirmed.");
    Ok(())
}

/// Calls the running host's local API (`~/.kith/serve/token` over its local endpoint).
async fn local_call(port: u16, method: &str, body: serde_json::Value) -> Result<serde_json::Value> {
    let (data, port) = service::reach(port, Use::Socket).map_err(service::no_host)?;
    let not_running =
        || anyhow::anyhow!("kith-serve isn't running here. Start it with `kith-serve install` (or `serve`).");
    let token = std::fs::read_to_string(data.join("token")).map_err(|_| not_running())?;
    // Over the host's local endpoint, never loopback TCP; a host with no such endpoint is an older one and says so.
    let (ok, v) = api::local::call(data, port, token.trim().to_owned(), method, &body, Duration::from_secs(20))
        .await
        .map_err(|why| if why.contains("older") { anyhow::anyhow!("{why}") } else { not_running() })?;
    if !ok {
        anyhow::bail!("{}", v["error"].as_str().unwrap_or("the host refused"));
    }
    Ok(v)
}

async fn pair(port: u16, as_json: bool) -> Result<()> {
    let hello = local_call(port, "hello", json!({})).await?;
    let p = local_call(port, "pairing", json!({})).await?;
    if as_json {
        println!(
            "{}",
            json!({
                "name": hello["name"], "computerId": hello["computerId"], "signKey": hello["signKey"],
                "boxKey": hello["boxKey"], "urls": p["urls"], "cloud": hello["cloud"],
                "pairingUrl": p["pairingUrl"], "expiresAt": p["expiresAt"],
            })
        );
        return Ok(());
    }
    let url = p["pairingUrl"].as_str().unwrap_or_default();
    let code = qrcode::QrCode::new(url.as_bytes())?;
    println!("{}", code.render::<qrcode::render::unicode::Dense1x2>().quiet_zone(true).build());
    println!("Scan with the Kith iOS app within 10 minutes, or open this link on the phone:\n{url}\n");
    if hello["cloud"].is_null()
        && p["urls"].as_array().is_none_or(|u| {
            !u.iter().any(|u| u.as_str().is_some_and(|u| u.contains("://100.") || u.contains(".ts.net")))
        })
    {
        println!(
            "Tip: the phone reaches this computer on the same network only. Turn on the Kith cloud or Tailscale to reach it from anywhere."
        );
    }
    Ok(())
}

async fn access(port: u16, action: AccessAction) -> Result<()> {
    let list = local_call(port, "accessRequests", json!({})).await?;
    let requests = list["requests"].as_array().cloned().unwrap_or_default();
    let (request, approve) = match action {
        AccessAction::List => {
            if requests.is_empty() {
                println!("No devices are asking for access.");
            }
            for r in &requests {
                println!(
                    "{}  {} ({}, {})  code {}",
                    r["requestId"].as_str().unwrap_or_default(),
                    r["deviceName"].as_str().unwrap_or_default(),
                    r["platform"].as_str().unwrap_or_default(),
                    r["email"].as_str().unwrap_or("no email"),
                    r["code"].as_str().unwrap_or("(waiting for the device)"),
                );
            }
            return Ok(());
        }
        AccessAction::Approve { request } => (request, true),
        AccessAction::Deny { request } => (request, false),
    };
    // A 6-digit code picks the request showing it; it must be the only one.
    let matching: Vec<&serde_json::Value> =
        requests.iter().filter(|r| r["requestId"] == request.as_str() || r["code"] == request.as_str()).collect();
    let [r] = matching.as_slice() else {
        anyhow::bail!("No single request matches {request}. See `kith-serve access list`.");
    };
    let id = r["requestId"].as_str().unwrap_or_default();
    local_call(port, "decideAccessRequest", json!({"requestId": id, "approve": approve})).await?;
    println!("{}", if approve { "Approved." } else { "Denied." });
    Ok(())
}

/// `kith link`: the account's other computers, and the ones asking to pair with this one.
async fn links(port: u16) -> Result<()> {
    let list = local_call(port, "peerComputers", json!({})).await?;
    let computers = list["computers"].as_array().cloned().unwrap_or_default();
    if computers.is_empty() {
        println!("This account has no other computer.");
    }
    for c in &computers {
        let mut says = match c["link"].as_str() {
            Some("paired") => "paired".to_owned(),
            Some("pending") => "pairing".to_owned(),
            _ => "not paired".to_owned(),
        };
        if c["letsIn"] == true {
            says.push_str(", lets it ask here");
        }
        println!(
            "{}  {}  ({says})",
            c["computerId"].as_str().unwrap_or_default(),
            c["name"].as_str().unwrap_or_default()
        );
    }
    for r in local_call(port, "peerRequests", json!({})).await?["requests"].as_array().into_iter().flatten() {
        let name = r["name"].as_str().unwrap_or_default();
        println!("{name} asks to pair with this computer. Allow it with `kith link '{name}' --accept`.");
    }
    Ok(())
}

/// `kith link NAME`: starts pairing and follows it until the other computer said yes or no.
async fn link(port: u16, which: &str) -> Result<()> {
    let mut v = local_call(port, "linkComputer", json!({ "computer": which })).await?;
    let cid = v["computerId"].as_str().unwrap_or_default().to_owned();
    let name = v["name"].as_str().unwrap_or(which).to_owned();
    let deadline = std::time::Instant::now() + Duration::from_secs(15 * 60);
    let mut said = String::new();
    loop {
        let state = v["state"].as_str().unwrap_or_default().to_owned();
        if state != said {
            match state.as_str() {
                "waiting" => println!("Asked {name}. Waiting for it to answer…"),
                "code" => println!(
                    "Code {}. Type it on {name} to allow this computer: kith link --accept",
                    v["code"].as_str().unwrap_or_default()
                ),
                "connecting" => println!("{name} said yes. Connecting to it…"),
                _ => {}
            }
            said = state.clone();
        }
        match state.as_str() {
            "paired" => {
                let agents: Vec<&str> =
                    v["agents"].as_array().into_iter().flatten().filter_map(|a| a["agent"].as_str()).collect();
                println!(
                    "Paired with {name}. Its agents: {}.",
                    if agents.is_empty() { "none".into() } else { agents.join(", ") }
                );
                return Ok(());
            }
            "denied" => anyhow::bail!("{name} refused the pairing."),
            "expired" | "none" => {
                anyhow::bail!("The pairing with {name} ended before it finished. Run `kith link {which}` again.")
            }
            _ => {}
        }
        if std::time::Instant::now() > deadline {
            anyhow::bail!("{name} hasn't finished pairing. `kith link {which}` again picks it up.");
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        v = local_call(port, "linkStatus", json!({ "computerId": cid })).await?;
    }
}

enum LinkAnswer {
    /// With the code, or asked for at the terminal.
    Accept(Option<String>),
    Deny,
}

/// `kith link [NAME] --accept [CODE]` / `--deny`: answers a computer asking to pair with this one. A yes needs the code the
/// other computer shows, typed by a person at this one.
async fn answer_link(port: u16, which: Option<String>, answer: LinkAnswer) -> Result<()> {
    use std::io::{BufRead, IsTerminal, Write};
    if matches!(answer, LinkAnswer::Accept(_)) && !std::io::stdin().is_terminal() {
        anyhow::bail!("A pairing is accepted by a person: run `kith link --accept` in a terminal on this computer.");
    }
    let list = local_call(port, "peerRequests", json!({})).await?;
    let requests = list["requests"].as_array().cloned().unwrap_or_default();
    let matching: Vec<&serde_json::Value> = requests
        .iter()
        .filter(|r| {
            which
                .as_deref()
                .is_none_or(|w| r["computerId"] == w || r["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(w)))
        })
        .collect();
    let r = match matching.as_slice() {
        [r] => *r,
        [] => anyhow::bail!("No computer is asking to pair with this one."),
        _ => anyhow::bail!("More than one computer asks to pair: name one, e.g. `kith link <name> --accept`."),
    };
    let id = r["requestId"].as_str().unwrap_or_default();
    let name = r["name"].as_str().unwrap_or_default();
    let LinkAnswer::Accept(code) = answer else {
        local_call(port, "decidePeerRequest", json!({"requestId": id, "decision": "deny"})).await?;
        println!("Refused {name}.");
        return Ok(());
    };
    let code = if let Some(c) = code {
        c
    } else {
        if r["codeShown"] != true {
            anyhow::bail!("{name} hasn't shown its code yet. Try again in a moment.");
        }
        print!("{name} asks to pair. Type the code {name} shows to allow it: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        line
    };
    local_call(port, "decidePeerRequest", json!({"requestId": id, "decision": "approve", "code": code.trim()})).await?;
    println!("Paired: {name} can ask this computer's agents.");
    Ok(())
}

/// Whether a host answers on `port`; port 0 is no port (`service::reach`), and nothing is knocked on.
async fn healthy(port: u16) -> bool {
    port != 0
        && http()
            .get(format!("http://127.0.0.1:{port}/health"))
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
}

fn port_text(port: u16) -> String {
    if port == 0 { "none".to_owned() } else { port.to_string() }
}

/// Reads the identity and token only; never creates them (that's `serve`'s job).
async fn info(port: u16, as_json: bool) -> Result<()> {
    let (dir, knock) = service::reach(port, Use::Files).map_err(service::no_host)?;
    let (Some(id), Ok(token)) = (identity::Identity::load(&dir)?, std::fs::read_to_string(dir.join("token"))) else {
        eprintln!("start kith-serve once first");
        std::process::exit(1);
    };
    let running = healthy(knock).await;
    let v = json!({
        "name": service::host_name(),
        "computerId": id.computer_id(),
        "signKey": id.sign_pub_b64(),
        "boxKey": id.box_pub_b64(),
        "version": env!("CARGO_PKG_VERSION"),
        // The port tried; 0 when this run has none to try.
        "port": knock,
        "token": token.trim(),
        "running": running,
    });
    if as_json {
        println!("{v}");
    } else {
        println!(
            "name:     {}\ncomputer: {}\nversion:  {}\nport:     {}\nrunning:  {running}",
            v["name"].as_str().unwrap_or_default(),
            v["computerId"].as_str().unwrap_or_default(),
            env!("CARGO_PKG_VERSION"),
            port_text(knock),
        );
    }
    Ok(())
}

/// Never blocks Claude Code: 1 s budget, all errors ignored.
async fn statusline(port: u16, wrapped: String) {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    // The user's line prints first and unchanged; the usage POST comes after and is capped short.
    // A run from another Kith home has no host: the line prints as ever and nothing is read or posted.
    let ingest = || async {
        if let Ok((data, port)) = service::reach(port, Use::Socket)
            && let Ok(token) = std::fs::read_to_string(data.join("token"))
        {
            let _ = api::local::post_to(
                data,
                port,
                "/ingest/statusline".to_owned(),
                token.trim().to_owned(),
                v.to_string(),
                Duration::from_millis(300),
            )
            .await;
        }
    };
    if !wrapped.trim().is_empty() {
        // The user's own status line gets the same JSON on stdin.
        use std::io::Write;
        if let Ok(mut child) = shell::line(&wrapped).std().stdin(std::process::Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input.as_bytes());
            }
            let _ = child.wait();
        }
        ingest().await;
        return;
    }
    let model = v["model"]["display_name"].as_str().unwrap_or("Claude");
    let mut line = model.to_owned();
    for (k, label) in [("five_hour", "5h"), ("seven_day", "7d")] {
        if let Some(p) = v["rate_limits"][k]["used_percentage"].as_f64() {
            let _ = write!(line, " · {label} {p:.0}%");
        }
    }
    println!("{line}");
    ingest().await;
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[allow(clippy::option_option)] // mirrors Sub::Link's --accept
    fn link(args: &[&str]) -> (Option<String>, Option<Option<String>>, bool) {
        let cli = Cli::try_parse_from(["kith-serve", "link"].iter().chain(args)).unwrap();
        let Some(Sub::Link { computer, accept, deny, .. }) = cli.cmd else { panic!("not link") };
        (computer, accept, deny)
    }

    #[test]
    fn the_suggested_link_answers_parse_as_meant() {
        // What `kith link` and its errors tell a person to type: the name stays the computer, never the code.
        assert_eq!(link(&["Mac mini", "--accept"]), (Some("Mac mini".into()), Some(None), false));
        assert_eq!(link(&["--accept"]), (None, Some(None), false));
        assert_eq!(
            link(&["Mac mini", "--accept", "123456"]),
            (Some("Mac mini".into()), Some(Some("123456".into())), false)
        );
        assert_eq!(link(&["Mac mini", "--deny"]), (Some("Mac mini".into()), None, true));
    }

    #[test]
    fn the_default_log_filter_lets_this_programs_info_lines_through() {
        // Built as `kith` the host's lines are kith::…, as `kith-serve` kith_serve::…; both must reach host.log.
        let subscriber = tracing_subscriber::fmt().with_env_filter(default_log_filter()).finish();
        tracing::subscriber::with_default(subscriber, || {
            assert!(tracing::enabled!(tracing::Level::INFO), "info from {} is filtered out", module_path!());
            assert!(!tracing::enabled!(tracing::Level::DEBUG));
        });
    }
}

#[cfg(all(test, windows))]
mod stop_event_tests {
    use super::*;

    #[tokio::test]
    async fn signalling_the_named_event_resolves_the_wait() {
        let name = format!("kith-serve-stop-test-{}", std::process::id());
        let waiting = name.clone();
        let wait = tokio::spawn(async move { stop_event_signalled(&waiting).await });
        // The wait makes the event itself; open it once it is there, then signal.
        let event = loop {
            if let Some(e) = kith_winsys::event::StopEvent::open(&name).unwrap() {
                break e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!wait.is_finished());
        event.signal().unwrap();
        tokio::time::timeout(Duration::from_secs(5), wait).await.unwrap().unwrap();
    }
}
