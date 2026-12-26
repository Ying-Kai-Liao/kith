//! The host's side of the daemon front (docs/plans/runtime-design.md section 1; M0c): the CLI asks the daemon first, the
//! daemon starts inside `kith serve`, and `kith kernel core-daemon` / `core-status` are the two small verbs around it.
//!
//! The CLI never depends on the daemon. A verb goes to the owner socket only when the table says the core serves it and
//! a daemon answers; otherwise (no daemon, a daemon that lacks a row this verb calls or reads it differently, a connection that broke, a
//! row the core does not answer yet, a command line the table does not spell) it runs exactly as it did before.
//! `kernel::route` has already sent the command line here; clap still parses everything this module declines.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;

use kith_kernel::paths::Paths;
use serde_json::{Value, json};

use crate::kernel;

/// The table rows the daemon answers today (`Core::call`). Any other row is `NotServed` there, and asking would only
/// cost a round trip. `kernel.version` is not one: the bash router asks `kith kernel version` of ONE binary (which
/// engines it has) before it execs that binary, and a daemon from another build would answer for itself.
const DAEMON_ROWS: &[&str] = &["paths"];

/// The variables `paths` reads (kith-kernel `paths::getenv`: `KITH_<name>`, else `HQ_<name>`). The caller sends these
/// and nothing else, so no token or other secret in its environment reaches the daemon.
const PATHS_VARS: &[&str] = &["KITH_STATE", "HQ_STATE", "KITH_HOME", "HQ_HOME", "KITH_AGENTS", "HQ_AGENTS"];

/// The holder's folder and secret file for this machine (made if missing), for the service job that makes the holder the
/// supervised root. The service layer asks here so `kith_core` is named only in this file and `main.rs`.
pub fn holder_files(folders: &Paths) -> anyhow::Result<(PathBuf, PathBuf)> {
    Ok(kith_core::holder_files(folders)?)
}

/// Reads a command line against the table and, if the daemon serves it and answers, prints its answer.
/// `Some(exit code)` when the command was handled; `None` when the caller carries on as before. `args[0]` is the
/// program label the router put in front.
pub fn try_cli(args: &[OsString]) -> Option<i32> {
    let words: Vec<&str> = args.iter().skip(1).map(|a| a.to_str()).collect::<Option<_>>()?;
    // A usage error is clap's to report (and, for a row Python still serves, never reaches here at all).
    let parsed = kith_api::cli::parse_argv(&words).ok()?;
    if !DAEMON_ROWS.contains(&parsed.method.name) {
        return None;
    }
    let home = kith_kernel::paths::process_home();
    let folders = kernel::folders(&home);
    // None: a path that is not UTF-8 can't be sent as JSON without changing it, so the verb runs embedded.
    let params = caller_view(parsed.method.name, parsed.params, &home)?;
    match kith_core::reach(&folders, parsed.method.name, &params, true) {
        kith_core::Reached::Answered(answer) => print_answer(parsed.method.name, &answer, parsed.format.as_deref()),
        // Said once, in the core log: a stderr line on every `kith paths` would end up in scripts' output.
        kith_core::Reached::Mismatch(note) => {
            kith_core::note_once(&folders, &note);
            None
        }
        _ => None,
    }
}

/// The variables `paths` reads, as this process has them. `var_os`: a variable that is not UTF-8 must not stop
/// `kith paths`; one paths reads is skipped if it is.
pub fn caller_env() -> serde_json::Map<String, Value> {
    PATHS_VARS
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), Value::String(std::env::var_os(k)?.into_string().ok()?))))
        .collect()
}

/// One read row asked of the daemon by the host itself (the event filter's authority questions, M2-15). `Some(answer)`
/// only when a daemon answered; no daemon, a refusal, a mismatch or a lost connection are all `None`, which the asker
/// must read as "no" for anything that grants.
#[cfg(test)]
pub fn ask(folders: &Paths, method: &str, params: &Value) -> Option<Value> {
    match kith_core::reach(folders, method, params, true) {
        kith_core::Reached::Answered(answer) => Some(answer),
        other => {
            // A test that expected an answer shows why it got none.
            eprintln!("core_front::ask {method}: {other:?}");
            None
        }
    }
}

/// What an owner-socket call came to, for the callers that must tell the core's "no" from a core that was not there
/// (M2-17: the owner's grants and the access requests fail closed on the second, and show the first as it was said).
pub enum Answer {
    Done(Value),
    /// The core ran the rules and refused (its words, or a call that does not fit the method's row).
    Refused(String),
    /// Nothing answered, or the connection ended before an answer: `lost` says the call had gone out and may have run.
    Down {
        why: String,
        lost: bool,
    },
}

/// One call of the owner's to the daemon. `repeatable` is for reads; a write is never sent a second time.
pub fn call_owner(folders: &Paths, method: &str, params: &Value, repeatable: bool) -> Answer {
    answer_of(kith_core::reach(folders, method, params, repeatable))
}

/// One write row of the Host principal's (`schedule.fire`, M4-5b), on a connection that proves the host secret, which only
/// the serve's own daemon has: any other daemon answers a mismatch (`Down`), which the caller reads as "try again". Never
/// sent twice.
pub fn call_host(folders: &Paths, method: &str, params: &Value) -> Answer {
    answer_of(kith_core::reach_as_host(folders, method, params, false))
}

/// Whether a module's switch file is there (`<core folder>/cutover/<module>.switch`), the core's one record of "this module
/// moved". Only its existence is read, never its content, for the one question the gate cannot answer when the core is
/// down: "was this module switched?". A host that cannot tell must not run the module's work from the old store.
pub fn switch_file_exists(folders: &Paths, module: &str) -> bool {
    folders.machine.join("core").join("cutover").join(format!("{module}.switch")).exists()
}

fn answer_of(reached: kith_core::Reached) -> Answer {
    match reached {
        kith_core::Reached::Answered(v) => Answer::Done(v),
        // A `busy` is the core's lock or connection limit, not its rules: nothing ran, and it said nothing about this
        // call. Read as a refusal it would be a definite no (a grant denied, an access request recorded as declined);
        // it fails closed like "core down" instead, and `lost: false` says nothing was sent.
        kith_core::Reached::Refused(kith_core::Error::Busy(why)) => Answer::Down { why, lost: false },
        kith_core::Reached::Refused(e) => Answer::Refused(e.to_string()),
        kith_core::Reached::NoDaemon => Answer::Down { why: "no core is running".to_owned(), lost: false },
        kith_core::Reached::Mismatch(note) => Answer::Down { why: note, lost: false },
        kith_core::Reached::Lost(why) => Answer::Down { why, lost: true },
    }
}

/// The host rows that say "not in sync" (the lease is gone), so sending one twice does no harm and a lost connection is
/// worth a second try (M2-10c): `changed` and `drop` run the same the second time. A failure to deliver either is still
/// `None`, which the host side must read as "not in sync", never as a lease it still holds. The rest (`link`, `unlink`,
/// `pulled`, `renew`) say a thing is so, and are never sent twice.
fn host_row_is_repeatable(method: &str) -> bool {
    // The claim reads, and `settle` (it only ends what the core confirms gone).
    matches!(method, "syncLease.changed" | "syncLease.drop" | "hostclaim.epoch" | "hostclaim.show" | "hostclaim.settle")
}

/// [`call_as_host`] that keeps what the core said: a refusal's words and "no daemon" are told apart (the claim adapter,
/// M3-10f, must not read a core that was not there as a claim that was refused, nor the other way round).
pub fn call_host_claims(folders: &Paths, method: &str, params: &Value) -> Answer {
    answer_of(kith_core::reach_as_host(folders, method, params, host_row_is_repeatable(method)))
}

/// One row the daemon takes from the host alone (the sync-lease writes, M2-10b), called on a connection that proves the
/// host secret. `Some(answer)` only when the daemon answered; any refusal, a missing daemon or a lost connection is `None`.
/// Only the relay owner's code calls this: the secret is made in this process's memory by the serve's own daemon
/// ([`start_beside_host`]) and read by `kith_core` from there, never written to a file, put in an environment or passed
/// to a child, and a write is never sent twice. A reason the host rows are not served here (a daemon too old for them, or
/// one without a Host) is logged once in the core log, apart from "no daemon".
// The authority gate (`cutover.mayServe`) is its caller today; the lease rows come with M3.
pub fn call_as_host(folders: &Paths, method: &str, params: &Value) -> Option<Value> {
    match kith_core::reach_as_host(folders, method, params, host_row_is_repeatable(method)) {
        kith_core::Reached::Answered(answer) => Some(answer),
        kith_core::Reached::Mismatch(note) => {
            kith_core::note_once(folders, &format!("host rows: {note}"));
            None
        }
        _ => None,
    }
}

/// A daemon started for a test of a caller that asks it (`ask`).
#[cfg(test)]
pub struct TestDaemon(kith_core::Daemon);

#[cfg(test)]
impl TestDaemon {
    pub fn stop(self) {
        self.0.stop();
    }

    /// The `turns` rows of a conversation: (id, state). Unix only: its callers are the real-core wake tests (a Unix socket daemon).
    #[cfg(unix)]
    pub fn turns(&self, conversation: &str) -> Vec<(i64, String)> {
        self.0.turns_of_for_test(conversation).expect("the turns")
    }

    /// The holder's first hello, for a test core that has none: the claims wait for it.
    pub fn reconciled(&self) {
        self.0.mark_reconciled_without_holder().expect("the reconcile mark");
    }
}

/// `kith migrate step authority` over `folders` (the file at `folders.secrets/auth.json`), in this process; the lines it
/// prints. Not while a daemon holds the core.
#[cfg(test)]
#[cfg(unix)]
pub fn step_authority_for_test(folders: &Paths, kernel: &std::path::Path) -> Result<Vec<String>, String> {
    kith_core::cutover(folders, kernel, &["step".to_owned(), "authority".to_owned()]).map_err(|e| e.to_string())
}

/// `kith migrate step claims` over `folders`, in this process: the claims are the core's, so `claim.attach` serves. The wake queue is switched
/// too (what a Mac that runs turns on the core has, WK6): a host test that queues a wake needs the core to take it. Not while a
/// daemon holds the core.
#[cfg(test)]
#[cfg(unix)]
pub fn step_claims_for_test(folders: &Paths, kernel: &std::path::Path) -> Result<Vec<String>, String> {
    let said =
        kith_core::cutover(folders, kernel, &["step".to_owned(), "claims".to_owned()]).map_err(|e| e.to_string())?;
    kith_core::mark_wake_switched_for_test(folders).map_err(|e| e.to_string())?;
    Ok(said)
}

/// Starts a daemon on `folders`, ready before it returns.
#[cfg(test)]
pub fn serve_for_test(folders: &Paths) -> TestDaemon {
    let d = kith_core::Daemon::spawn_as_host(folders, || false);
    d.ready(std::time::Duration::from_secs(30)).expect("the daemon serves");
    TestDaemon(d)
}

/// The caller's view of the environment, for the methods that read it: the daemon's own environment is not the one
/// this process has (a hook or an agent run has its own `KITH_HOME`, `HOME`, `KITH_STATE` ...). `None` when the home or
/// the kernel folder is not UTF-8: the daemon would be told another path than the caller has.
fn caller_view(method: &str, mut params: Value, home: &std::path::Path) -> Option<Value> {
    if method == "paths" {
        let env = caller_env();
        let object = params.as_object_mut().expect("parsed params are an object");
        if !object.contains_key("kernel") {
            let kernel: PathBuf = kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
            object.insert("kernel".into(), json!(kernel.to_str()?));
        }
        object.insert("home".into(), json!(home.to_str()?));
        object.insert("env".into(), Value::Object(env));
    }
    Some(params)
}

/// Prints what the embedded verb prints, from the daemon's answer.
fn print_answer(method: &str, answer: &Value, format: Option<&str>) -> Option<i32> {
    let out = if method == "kernel.version" {
        format!("{answer}\n")
    } else {
        let folders = folders_from(answer)?;
        match format {
            Some("--json") => format!("{}\n", folders.json()),
            Some("--sh") => folders.sh(),
            _ => folders.text(),
        }
    };
    // A failed write is the end of it (exit 1): running the embedded verb after a partial print would print twice.
    let mut stdout = std::io::stdout().lock();
    Some(i32::from(!(stdout.write_all(out.as_bytes()).is_ok() && stdout.flush().is_ok())))
}

fn folders_from(answer: &Value) -> Option<Paths> {
    let get = |k: &str| answer.get(k)?.as_str().map(PathBuf::from);
    Some(Paths {
        home: get("KITH_HOME")?,
        state: get("KITH_STATE")?,
        agents: get("KITH_AGENTS")?,
        home_real: get("KITH_HOME_REAL")?,
        state_real: get("KITH_STATE_REAL")?,
        agents_real: get("KITH_AGENTS_REAL")?,
        machine: get("KITH_MACHINE")?,
        secrets: get("KITH_SECRETS")?,
        logs: get("KITH_LOGS")?,
        cache: get("KITH_CACHE")?,
        store: get("KITH_STORE")?,
    })
}

/// A `secrets.*` row on the owner socket, for the host's vault (M2-7): the host may not name the core elsewhere, so
/// this is its one door to the envelope. Waits up to `wait` for a daemon that is still starting; every other outcome
/// (no daemon, a daemon of another version, a lost connection, a refusal such as a locked key store) is an error whose
/// text says why. The rows are idempotent, so a lost connection is retried once inside `reach`.
#[cfg_attr(test, allow(dead_code, reason = "tests use the in-memory link"))]
pub fn secrets_call(method: &str, params: &Value, wait: std::time::Duration) -> anyhow::Result<Value> {
    secrets_call_at(&kernel::folders(&kith_kernel::paths::process_home()), method, params, wait)
}

#[cfg_attr(test, allow(dead_code, reason = "tests use the in-memory link"))]
fn secrets_call_at(folders: &Paths, method: &str, params: &Value, wait: std::time::Duration) -> anyhow::Result<Value> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        // `secrets.get` is the one row that returns a value, and the daemon gives it to the host alone: the secret only
        // this serve's own daemon thread made. Every other row is the owner's, on the owner token.
        let reached = if method == "secrets.get" {
            kith_core::reach_as_host(folders, method, params, true)
        } else {
            kith_core::reach(folders, method, params, true)
        };
        match reached {
            kith_core::Reached::Answered(answer) => return Ok(answer),
            kith_core::Reached::Refused(e) => anyhow::bail!("{e}"),
            kith_core::Reached::NoDaemon if std::time::Instant::now() < deadline && !crate::service::is_exiting() => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            kith_core::Reached::NoDaemon => {
                let status = kith_core::status(folders);
                let why = |k: &str| status["core"][k].as_str().unwrap_or("-").to_owned();
                anyhow::bail!(
                    "the core is not running ({}: {}; kith doctor says more; secrets need it)",
                    why("state"),
                    why("note")
                )
            }
            kith_core::Reached::Mismatch(note) => anyhow::bail!("the running core does not fit this host: {note}"),
            kith_core::Reached::Lost(why) => anyhow::bail!("the connection to the core ended: {why}"),
        }
    }
}

/// The vault's typed client of the envelope: one function per `secrets.*` row, with the refusal text callers show.
/// `vault.rs` keeps the rules (moving old records, ordering); the way to the core is only here.
#[cfg_attr(test, allow(dead_code, reason = "tests use the in-memory link"))]
pub mod secrets {
    use super::{secrets_call, secrets_has_waiting};
    use anyhow::{Result, anyhow};
    use serde_json::{Value, json};
    use std::time::Duration;

    #[allow(clippy::needless_pass_by_value, reason = "used as a map_err callback")]
    pub(super) fn refused(e: anyhow::Error) -> anyhow::Error {
        // The daemon's own detail is for `kith doctor`; the person sees one sentence.
        if format!("{e:#}").contains("the core is not running") {
            return anyhow!(
                "Kith's core isn't running on your Mac. Run `kith doctor` to see why, then try again. Nothing was changed."
            );
        }
        anyhow!(
            "Secure credential storage refused: {e:#}. Credentials are never saved as plain text, and nothing was changed."
        )
    }

    fn call(method: &str, params: &Value, wait: Duration) -> Result<Value> {
        secrets_call(method, params, wait).map_err(refused)
    }

    /// Loads the machine's key (making it on a first use), waiting up to `wait` for a daemon that is starting.
    pub fn open(wait: Duration) -> Result<()> {
        call("secrets.open", &json!({}), wait).map(drop)
    }

    /// One try: `has` runs on message paths, which must not wait for a core that is not there.
    pub fn has(name: &str) -> Result<bool> {
        Ok(call("secrets.has", &json!({"name": name}), Duration::ZERO)?["has"] == true)
    }

    pub fn has_waiting(name: &str, wait: Duration) -> Result<bool> {
        secrets_has_waiting(name, wait).map_err(refused)
    }

    pub fn delete(name: &str) -> Result<bool> {
        Ok(call("secrets.delete", &json!({"name": name}), Duration::ZERO)?["deleted"] == true)
    }

    pub fn get(name: &str) -> Result<Option<String>> {
        let answer = call("secrets.get", &json!({"name": name}), Duration::ZERO)?;
        if answer["found"] != true {
            return Ok(None);
        }
        answer["value"]
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| anyhow!("The credential store answered without a value"))
    }

    pub fn put(name: &str, value: &str) -> Result<()> {
        call("secrets.put", &json!({"name": name, "value": value}), Duration::ZERO).map(drop)
    }
}

/// Whether the envelope holds `name`, for the paths that decide whether a secret must be unlocked (a bot starting).
/// Unlike [`secrets_call`] it never reads "cannot ask" as "no": it waits up to `wait` while the daemon is not yet
/// answering (starting, or a command holding the core) and then fails, with the reason. The one honest "no" without an
/// answer is a computer with no core database at all: nothing was ever sealed there.
#[cfg_attr(test, allow(dead_code, reason = "tests use the in-memory link"))]
pub fn secrets_has_waiting(name: &str, wait: std::time::Duration) -> anyhow::Result<bool> {
    secrets_has_at(&kernel::folders(&kith_kernel::paths::process_home()), name, wait)
}

#[cfg_attr(test, allow(dead_code, reason = "tests use the in-memory link"))]
fn secrets_has_at(folders: &Paths, name: &str, wait: std::time::Duration) -> anyhow::Result<bool> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match kith_core::reach(folders, "secrets.has", &json!({"name": name}), true) {
            kith_core::Reached::Answered(answer) => return Ok(answer["has"] == true),
            kith_core::Reached::NoDaemon => {
                let status = kith_core::status(folders);
                let state = status["core"]["state"].as_str().unwrap_or("-");
                if state == "no-core" {
                    return Ok(false);
                }
                // A leaving host stops waiting: the core goes with it, and the runtime waits for this thread.
                if std::time::Instant::now() >= deadline || crate::service::is_exiting() {
                    anyhow::bail!(
                        "the core is not running ({state}: {}; kith doctor says more; secrets need it)",
                        status["core"]["note"].as_str().unwrap_or("-")
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            kith_core::Reached::Refused(e) => anyhow::bail!("{e}"),
            kith_core::Reached::Mismatch(note) => anyhow::bail!("the running core does not fit this host: {note}"),
            kith_core::Reached::Lost(why) => anyhow::bail!("the connection to the core ended: {why}"),
        }
    }
}

// --- run tokens (M2-13) -----------------------------------------------------------------------------------------------

/// What a run needs to be minted. An empty room or project is left out.
pub struct RunWho<'a> {
    pub person: &'a str,
    pub agent: &'a str,
    pub conversation: &'a str,
    pub room: Option<&'a str>,
    pub project: Option<&'a str>,
    /// A room person's run: the people the turn is for (empty for everyone else).
    pub members: &'a [String],
    /// A room person's run: the room's message the turn answers (stored in the token, `feedPost` reads it).
    pub trigger: Option<&'a str>,
}

/// A run token the core minted. The token is shown once, here, and goes into the run's environment; Debug leaves it out.
pub struct CoreRun {
    pub run_id: String,
    pub token: String,
    /// The core's run socket, as the daemon says it.
    pub socket: PathBuf,
    paths: Paths,
}

impl std::fmt::Debug for CoreRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreRun").field("run_id", &self.run_id).finish_non_exhaustive()
    }
}

/// What asking the core to mint came to.
#[derive(Debug)]
pub enum Minted {
    Run(Box<CoreRun>),
    /// The core answered and said no (a revoked person): the run gets no token, and the host's own table is NOT asked
    /// in its place.
    Refused,
    /// No daemon answers, or it cannot mint (an older one, a connection that broke). With the switch on the caller
    /// gives the run no token (the core is the authority); only with it off does the host mint in its own table.
    Unavailable,
}

/// The folders of this process's view, for the run-token calls.
pub fn process_folders() -> Paths {
    kernel::folders(&kith_kernel::paths::process_home())
}

pub fn mint_run(who: &RunWho<'_>) -> Minted {
    mint_run_in(&process_folders(), who)
}

pub fn mint_run_in(paths: &Paths, who: &RunWho<'_>) -> Minted {
    let mut params = json!({"agent": who.agent, "person": who.person, "conversation": who.conversation});
    for (k, v) in [("room", who.room), ("project", who.project), ("trigger", who.trigger)] {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            params[k] = json!(v);
        }
    }
    if !who.members.is_empty() {
        params["members"] = json!(who.members);
    }
    // A mint is a write: never sent twice.
    match kith_core::reach(paths, "run.mint", &params, false) {
        kith_core::Reached::Answered(a) => {
            let text = |k: &str| a.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_owned);
            match (text("runId"), text("token"), text("socket")) {
                (Some(run_id), Some(token), Some(socket)) => Minted::Run(Box::new(CoreRun {
                    run_id,
                    token,
                    socket: PathBuf::from(socket),
                    paths: paths.clone(),
                })),
                _ => Minted::Unavailable,
            }
        }
        kith_core::Reached::Refused(kith_core::Error::NotAllowed(_)) => Minted::Refused,
        _ => Minted::Unavailable,
    }
}

/// Who the core says a guest's token is, for a connection to host.sock from process `pid` (`run.resolve`): the token must be
/// live, bound, the process must be the run's or below it and the run's people must still be allowed. `None` for every
/// refusal and for a core that does not answer: the host never decides for a guest on its own. Blocking.
pub fn resolve_run(token: &str, pid: u32) -> Option<crate::runauth::RunIdentity> {
    resolve_run_in(&process_folders(), token, pid)
}

pub fn resolve_run_in(paths: &Paths, token: &str, pid: u32) -> Option<crate::runauth::RunIdentity> {
    let kith_core::Reached::Answered(a) =
        kith_core::reach(paths, "run.resolve", &json!({"token": token, "pid": pid}), true)
    else {
        return None;
    };
    let text = |k: &str| a.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_owned);
    Some(crate::runauth::RunIdentity {
        person: text("person")?,
        agent: text("agent")?,
        room: text("room"),
        run_id: text("runId")?,
        scope: crate::runauth::TokenScope::Guest,
        // The core's conversation is the host's session: `grant_for` minted it as that.
        session: text("conversation")?,
        project: text("project"),
        reply: None,
        trigger: text("trigger"),
        interactive: false,
        schedule: None,
        owner_channel: false,
        team: None,
        members: a
            .get("members")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    })
}

impl CoreRun {
    /// Binds the run to the process it was started as: the call to make (it asks the core, so on a blocking thread). False
    /// when the core did not bind it (the token then resolves for nobody).
    pub fn bind_job(&self) -> impl FnOnce(u32) -> bool + Send + 'static {
        let (paths, run_id) = (self.paths.clone(), self.run_id.clone());
        move |pid| {
            let answer = kith_core::reach(&paths, "run.bind", &json!({"runId": run_id, "pid": pid}), false);
            matches!(answer, kith_core::Reached::Answered(a) if a["bound"] == true)
        }
    }

    /// Ends the run's token on a thread of its own and does not wait for it: a grant ends where a run's task ends, and a
    /// busy core must not hold that task (or an async worker) for the length of its answer. Nothing to do when the core is
    /// gone: a restart ended it already.
    pub fn end_detached(&self) {
        let (paths, run_id) = (self.paths.clone(), self.run_id.clone());
        let end = move || {
            let _ = kith_core::reach(&paths, "run.end", &json!({"runId": run_id}), false);
        };
        // No thread to spawn is a process in trouble: end it here rather than leave a token behind.
        if let Err(e) = std::thread::Builder::new().name("kith-run-end".into()).spawn(end.clone()) {
            drop(e);
            end();
        }
    }
}

/// The methods `kith kernel core-call` may reach: the held-terminal ones the bash `kith` needs (M1-7), and the
/// writes `kith-auth` mirrors into the core until M2-18 makes the core the authority (a revoke, its undo, a person's
/// removal, a bot's and a membership's; each is idempotent there, so a replay after a lost answer is harmless). `MIRROR_METHOD` in
/// kernel/bin/kith-auth must stay inside this list: kernel/tests/kith-auth-core-mirror-check fails when it does not.
const CORE_CALL_METHODS: &[&str] = &[
    "terminal.open",
    "terminal.attach",
    "terminal.list",
    // the kernel takers' claim rows (P5), see kernel/bin/kith-sessions and kith-wake
    "claim.external",
    "claim.attach",
    "claim.release",
    "claim.sweepPerson",
    "claim.list",
    "claim.epoch",
    // the SessionStart hook's record once the transcripts are the core's (transcripts P1), see kernel/bin/kith-sessions
    "session.record",
    "people.suspend",
    "people.undo",
    "people.removePerson",
    "people.removeBot",
    "people.revoke",
    // the reads `kith-auth` routes here once auth.json is a tombstone (M2-23), see `ROUTED_READS`
    "people.who",
    "people.granted",
    "people.may",
    "people.resolve",
    "people.listPeople",
    "people.retired",
    "people.budgets",
    "people.ledger",
    "people.botsCap",
    "people.personCap",
    "people.secretsView",
    // the card writes `kith-auth` routes here (C-a, C-b), see `ROUTED_WRITES`
    "people.access",
    "people.helper",
    "people.job",
    // the secret writers and `agent-access ... domain` (S-b), see `ROUTED_WRITES`
    "people.secretSet",
    // the removers (kith-auth `unset`, `account --rm`, `connector close|purge|drop`): an account's variables unset, its close
    // mark, and the references' drop. The core runs them as routed writes and they only take access away.
    "people.secretUnset",
    "people.secretClose",
    "people.secretDrop",
    "people.secretGrant",
    "people.secretRevoke",
    "people.secretEnv",
    "people.secretOwner",
    "people.secretShare",
    "people.secretBrowser",
    "people.agentAccess",
    // `kith-auth routines`: the owner's switch on one share
    "people.routines",
    // `kith-auth ledger --rm`, see `ROUTED_WRITES`
    "people.removeGrant",
    // `kith people grant`, see `ROUTED_WRITES`; `people.revoke` above is the mirror's and takes the same call
    "people.grant",
    // `kith schedule` once the schedules are the core's (bin/kith, kernel/lib/kith_sched_core.py): the reads, the edits of a
    // jobs.json and the run-now. Owner only like the rest; nothing here runs without a daemon.
    "schedule.jobs",
    "schedule.runs",
    "schedule.put",
    "schedule.drop",
    "schedule.setPaused",
    "schedule.key",
    "schedule.runNow",
    // the probe before a Keychain write: only a daemon that is switched answers it, see `DAEMON_ONLY_READS`
    "people.revision",
    // a guest door's row on a switched Mac (kernel/lib/kith_door_core.py): start, mark live, end and the sweep. Daemon only (not
    // embedded: no daemon is exit 3, which the caller reads as "no answer"). Exit 4 also covers a bad call, so only `doors.start`
    // reads it as a refusal.
    "doors.start",
    "doors.markLive",
    "doors.end",
    "doors.sweep",
    // `kith wake` once the queue is the core's (kernel/lib/kith_wake_core.py, `kith kernel wake`, the terminal exit's
    // `wake.released`). Daemon only: with no daemon the call is exit 3 and nothing was written. `wake.tick` is the host's.
    "wake.enqueue",
    "wake.withdraw",
    "wake.withdrawPerson",
    "wake.take",
    "wake.done",
    "wake.back",
    "wake.queueList",
    "wake.queueStatus",
    "wake.wait",
    "wake.released",
    // `kith rename` (`kernel rename`): the owner's rename of an agent and the record read the host follows. Daemon only; no embedded
    // run, because the rename must never run beside the Python `kith-auth` (the core refuses it unless authority is switched).
    "agents.rename",
    "agents.renames",
    // `kith ask` once the asks are the core's (`kernel ask`, kernel/bin/kith-ask forwards there): the ledger's rows. Daemon only,
    // like the wake rows: a core that does not answer is a refusal, nothing is written. `ask.unpark` is here for `--reply`; `ask.revokeEverywhere` is
    // the revoke order's, not here.
    "ask.open",
    "ask.settle",
    "ask.finish",
    "ask.post",
    "ask.read",
    "ask.park",
    "ask.capTold",
    "ask.end",
    "ask.to",
    "ask.delegations",
    "ask.record",
    "ask.limits",
    "ask.unpark",
];

/// The methods `kith-auth` routes to the core on the authority tombstone. Each is sent with `viaSwitch: true`, so the core
/// refuses it unless authority is switched (a rollback leaves the file the truth); core-call refuses one without it, and a
/// `people.botsCap` that sets the cap, which is a write the mirror never sends. (`people.resolve` with `takeOnce` uses up a
/// grant, so it is a write too; the core fences it the same way.)
const ROUTED_READS: &[&str] = &[
    "people.who",
    "people.granted",
    "people.may",
    "people.resolve",
    "people.listPeople",
    "people.retired",
    "people.budgets",
    "people.ledger",
    "people.botsCap",
    "people.personCap",
    "people.secretsView",
];

/// The card writes `kith-auth` routes to the core on the tombstone: an escape card's always, a helper's, the No of a job.
/// They widen access, so core-call refuses one without `viaSwitch: true` (the core refuses it unless authority is
/// switched), and none is on `kith_core::EMBEDDED_WRITES`: a write with no daemon exits 3 and nothing runs.
const ROUTED_WRITES: &[&str] = &[
    "people.access",
    "people.helper",
    "people.job",
    "people.secretSet",
    "people.secretUnset",
    "people.secretClose",
    "people.secretDrop",
    "people.secretGrant",
    "people.secretRevoke",
    "people.secretEnv",
    "people.secretOwner",
    "people.secretShare",
    "people.secretBrowser",
    "people.agentAccess",
    // `kith-auth routines`: the owner's switch on one share
    "people.routines",
    // `kith-auth ledger --rm`: it only takes away, but only the daemon runs it
    "people.removeGrant",
    // `kith people grant` (kernel/lib/kith_people_access.py): a write that widens access, so it needs `viaSwitch`
    "people.grant",
];

/// A read that only a switched daemon answers: `kith-auth set` asks it before it writes a Keychain item, so that no daemon,
/// or authority back on auth.json, stops it with exit 3 before anything is stored. Not on `kith_core::EMBEDDED_READS`.
const DAEMON_ONLY_READS: &[&str] = &["people.revision"];

/// How long to look for a daemon that is just starting (its socket refuses, or it holds the lock) before giving up.
/// Inside kith-auth's `CORE_CALL_SECS`, which it waits under auth.json.lock.
#[cfg(unix)]
const DAEMON_APPEARS: std::time::Duration = std::time::Duration::from_millis(1500);

/// No daemon answered: run the write inside an embedded core (the same lock, so never alongside a live daemon). When the
/// lock is held (a daemon starting, or another embedded command) the daemon is asked again until `DAEMON_APPEARS` passes.
/// No core file yet answers `{"noCore":true}` and exit 0: a fresh install has nothing to keep in step. 0 ran, 3 nothing ran,
/// 4 the core refused the call, 5 it failed after it may have written.
#[cfg(unix)]
fn core_call_embedded(folders: &Paths, method: &str, params: &Value) -> CallEnd {
    let started = std::time::Instant::now();
    loop {
        match kith_core::call_authority_embedded(folders, method, params) {
            Ok(kith_core::EmbeddedCall::Answered(answer)) => return CallEnd::Answered(answer),
            Ok(kith_core::EmbeddedCall::NoCore(dir)) => {
                eprintln!("no core db at {}: nothing to update", dir.display());
                return CallEnd::Answered(json!({"noCore": true}));
            }
            Ok(kith_core::EmbeddedCall::Busy) => {
                // A daemon that came up meanwhile is used, never raced.
                match kith_core::reach(folders, method, params, false) {
                    kith_core::Reached::Answered(answer) => return CallEnd::Answered(answer),
                    kith_core::Reached::Refused(kith_core::Error::Busy(why)) => return CallEnd::NoAnswer(why, 3),
                    kith_core::Reached::Refused(e) => return CallEnd::Refused(e.to_string()),
                    _ => {}
                }
                if started.elapsed() >= DAEMON_APPEARS {
                    return CallEnd::NoAnswer("no core daemon answers, and another core holds the lock".to_owned(), 3);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return CallEnd::of_error(&e),
        }
    }
}

/// `session.record` with no daemon (transcripts P1): an embedded core that takes the lock WITHOUT waiting. A held lock is
/// exit 3 at once (nothing ran, the hook's spool entry stays for the daemon's drain): a hook has five seconds. No core file
/// yet is exit 3 too: there is no core to be the registry's writer, so the hook keeps its entry. 0 answered (the answer may
/// be a `refused` as data), 4 refused, 5 failed after it may have written.
#[cfg(unix)]
fn record_embedded(folders: &Paths, method: &str, params: &Value) -> CallEnd {
    match kith_core::call_transcripts_embedded(folders, method, params) {
        Ok(kith_core::EmbeddedCall::Answered(answer)) => CallEnd::Answered(answer),
        Ok(kith_core::EmbeddedCall::NoCore(dir)) => {
            CallEnd::NoAnswer(format!("no core db at {}: nothing recorded", dir.display()), 3)
        }
        Ok(kith_core::EmbeddedCall::Busy) => {
            CallEnd::NoAnswer("no core daemon answers, and another core holds the lock".to_owned(), 3)
        }
        Err(e) => CallEnd::of_error(&e),
    }
}

/// What a core call came to, in the three ends the callers tell apart (`kernel/lib/kith_claims.py`): an answer (a refusal can be
/// data in it), a rejection (nothing ran: exit 4) and no answer (exit 3: nothing ran, the caller falls back; exit 5: lost
/// after sending, a claim may or may not have been made).
pub enum CallEnd {
    Answered(Value),
    Refused(String),
    NoAnswer(String, i32),
}

impl CallEnd {
    #[cfg(unix)]
    fn of_error(e: &kith_core::Error) -> Self {
        let why = e.to_string();
        match e {
            kith_core::Error::NoSuchMethod(_)
            | kith_core::Error::BadParams(_)
            | kith_core::Error::NotAllowed(_)
            | kith_core::Error::NotServed(_)
            | kith_core::Error::Refused(_)
            | kith_core::Error::Stopped(_) => Self::Refused(why),
            kith_core::Error::Io(_) => Self::NoAnswer(why, 5),
            _ => Self::NoAnswer(why, 3),
        }
    }
}

/// One owner-socket call of `method`, as `kith kernel core-call` makes it, without the checks of its command line: the
/// daemon, else (no daemon) the embedded core for the rows that run without one (`claim.sweepPerson`, a revoke must reach a
/// person's runs while serve is stopped; `session.record`). Only a read is sent again when the connection breaks.
fn core_call_dispatch(method: &str, params: &Value) -> CallEnd {
    let folders = kernel::folders(&kith_kernel::paths::process_home());
    // Only a list (or a read) is repeated when the connection breaks: an open or a ticket may have run.
    let repeatable = matches!(
        method,
        "terminal.list"
            | "claim.list"
            | "claim.epoch"
            | "schedule.jobs"
            | "schedule.runs"
            | "wake.queueList"
            | "wake.queueStatus"
            | "ask.delegations"
            | "ask.record"
            | "ask.limits"
            | "ask.to"
    );
    match kith_core::reach(&folders, method, params, repeatable) {
        kith_core::Reached::Answered(answer) => CallEnd::Answered(answer),
        // Busy: nothing ran, and the core did not decide; exit 3 like "no daemon" (a hook keeps its spool entry).
        kith_core::Reached::Refused(kith_core::Error::Busy(why)) => CallEnd::NoAnswer(why, 3),
        kith_core::Reached::Refused(e) => CallEnd::Refused(e.to_string()),
        #[cfg(unix)]
        // The revoke stopgap before M2-23: a revoke made in kith-auth reaches the core even with `kith serve` stopped.
        // The terminal methods need the daemon's sockets.
        kith_core::Reached::NoDaemon if kith_core::embedded(method) => core_call_embedded(&folders, method, params),
        #[cfg(unix)]
        kith_core::Reached::NoDaemon if method == "session.record" => record_embedded(&folders, method, params),
        kith_core::Reached::NoDaemon => CallEnd::NoAnswer("no core daemon answers".to_owned(), 3),
        kith_core::Reached::Mismatch(note) => CallEnd::NoAnswer(note, 3),
        kith_core::Reached::Lost(note) => CallEnd::NoAnswer(note, 5),
    }
}

/// One call of a held-terminal method, in process, as `kith kernel core-call` makes it (the one-run-path launch of `kith AGENT --held`).
/// No time limit: opening a terminal starts an engine. A method that is not one of the callable ones is no answer.
pub fn core_call_open(method: &str, params: &Value) -> CallEnd {
    if !CORE_CALL_METHODS.contains(&method) {
        return CallEnd::NoAnswer(format!("core-call: {method} is not one of {}", CORE_CALL_METHODS.join(", ")), 2);
    }
    core_call_dispatch(method, params)
}

/// [`core_call_dispatch`] for the kernel takers of `kith kernel threads` (the writer claims, the registry's record): the
/// methods are theirs alone and the call ends within `limit`, because nothing underneath has a deadline of its own that
/// fits a `SessionStart` hook (five seconds in all) or a launch. Running out of time is no answer, exit 5: the call may have
/// run.
pub fn core_call_within(method: &str, params: &Value, limit: std::time::Duration) -> CallEnd {
    debug_assert!(CORE_CALL_METHODS.contains(&method));
    let (tx, rx) = std::sync::mpsc::channel();
    let (m, p) = (method.to_owned(), params.clone());
    std::thread::spawn(move || {
        let _ = tx.send(core_call_dispatch(&m, &p));
    });
    rx.recv_timeout(limit).unwrap_or_else(|_| CallEnd::NoAnswer("the core did not answer in time".to_owned(), 5))
}

/// One owner call of a `page.*` row for `kith page` (`page_cmd`), by the same route as `core_call_within` but not on
/// `CORE_CALL_METHODS`: that list is what the host's own clients may reach, and `page.bind` is the owner's shell alone.
/// Daemon only (no embedded run: a fill is two claim transactions beside the running core). Not repeated when the
/// connection breaks. Any other method is no answer.
pub fn page_call(method: &str, params: &Value, limit: std::time::Duration) -> CallEnd {
    if !matches!(method, "page.get" | "page.fill" | "page.bind") {
        return CallEnd::NoAnswer(format!("page_call: {method} is not a page row"), 2);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (m, p) = (method.to_owned(), params.clone());
    std::thread::spawn(move || {
        let _ = tx.send(core_call_dispatch(&m, &p));
    });
    rx.recv_timeout(limit).unwrap_or_else(|_| CallEnd::NoAnswer("the core did not answer in time".to_owned(), 5))
}

/// `kith kernel core-call METHOD --params-stdin`: one owner-socket call, the JSON answer on stdout. 0 answered (for the
/// people.* writes with no daemon: ran in an embedded core, or `{"noCore":true}` when there is no core to update), 3 no
/// daemon answers and nothing ran (the caller falls back), 4 refused, 5 lost after sending, 2 usage.
pub fn core_call(method: &str, params_stdin: bool) -> i32 {
    if !CORE_CALL_METHODS.contains(&method) {
        eprintln!("core-call: {method} is not one of {}", CORE_CALL_METHODS.join(", "));
        return 2;
    }
    if !params_stdin {
        eprintln!("core-call: the params are read from stdin: pass --params-stdin");
        return 2;
    }
    let mut text = String::new();
    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
        eprintln!("core-call: params on stdin are not text");
        return 2;
    }
    let params: Value =
        if text.trim().is_empty() { json!({}) } else { serde_json::from_str(&text).unwrap_or(Value::Null) };
    if !params.is_object() {
        eprintln!("core-call: params must be a JSON object");
        return 2;
    }
    if ROUTED_WRITES.contains(&method) && params.get("viaSwitch").and_then(Value::as_bool) != Some(true) {
        eprintln!("core-call: {method} is for kith-auth's router: it needs viaSwitch: true");
        return 2;
    }
    if DAEMON_ONLY_READS.contains(&method) && params.get("viaSwitch").and_then(Value::as_bool) != Some(true) {
        eprintln!("core-call: {method} is for kith-auth's router: it needs viaSwitch: true");
        return 2;
    }
    if ROUTED_READS.contains(&method)
        && (params.get("viaSwitch").and_then(Value::as_bool) != Some(true)
            || params.get("amount").is_some_and(|a| !a.is_null()))
    {
        eprintln!("core-call: {method} is for kith-auth's router: it needs viaSwitch: true and no amount");
        return 2;
    }
    match core_call_dispatch(method, &params) {
        CallEnd::Answered(answer) => {
            println!("{answer}");
            0
        }
        CallEnd::Refused(why) => {
            eprintln!("{why}");
            4
        }
        CallEnd::NoAnswer(why, code) => {
            eprintln!("{why}");
            code
        }
    }
}

/// How long an account call waits for a core that is starting, or that another command holds (a launch's mark takes milliseconds).
const ACCOUNT_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

/// One owner `account.*` call (accounts-s1): over the owner socket, else in an embedded core. A read may be sent again when the connection breaks; a write never is, so a lost answer is an error that
/// says the write may have happened.
pub fn account_call(folders: &Paths, method: &str, params: &Value, read: bool) -> Result<Value, String> {
    let started = std::time::Instant::now();
    loop {
        match kith_core::reach(folders, method, params, read) {
            kith_core::Reached::Answered(v) => return Ok(v),
            kith_core::Reached::Refused(e) => return Err(e.to_string()),
            kith_core::Reached::Mismatch(note) => return Err(note),
            kith_core::Reached::Lost(why) => {
                return Err(format!(
                    "the connection to the core ended: {why}{}",
                    if read { "" } else { " (the change may have been made)" }
                ));
            }
            kith_core::Reached::NoDaemon => {}
        }
        #[cfg(unix)]
        match kith_core::call_account_embedded(folders, method, params) {
            Ok(kith_core::EmbeddedCall::Answered(v)) => return Ok(v),
            Ok(kith_core::EmbeddedCall::NoCore(dir)) => {
                return Err(format!("accounts moved to the core, but there is no core database at {}", dir.display()));
            }
            Ok(kith_core::EmbeddedCall::Busy) => {}
            Err(e) => return Err(e.to_string()),
        }
        if cfg!(not(unix)) {
            return Err("the core is not available on this system".to_owned());
        }
        if started.elapsed() >= ACCOUNT_WAIT {
            return Err("accounts moved to the core, but no core answers and another command holds it".to_owned());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Where the core finds the kernel's `kith` for the tools a guest run reaches on run.sock (recall, memory search,
/// project-id): the way the host finds it for its own launches, asked again on every call.
fn tell_the_core_the_kernel() {
    kith_core::set_kernel_finder(crate::agent::hq::bin);
}

/// `kith serve` has the daemon front start beside the host. It never waits for it and never fails on it: a core that
/// will not start is a line in the core log and a status for `kith doctor`, and the host goes on.
pub fn start_beside_host() -> kith_core::Daemon {
    tell_the_core_the_kernel();
    // The one daemon that has a Host: it makes the host secret in this process's memory.
    kith_core::Daemon::spawn_as_host(&kernel::folders(&kith_kernel::paths::process_home()), crate::service::is_exiting)
}

/// `kith kernel core-daemon`: the daemon front alone, in the foreground. Prints `ready` once it serves and
/// `served=N` when stdin closes, which is how it is stopped. The difftest and the end-to-end tests run it.
pub fn run_foreground() -> i32 {
    tell_the_core_the_kernel();
    let daemon = kith_core::Daemon::spawn(&kernel::folders(&kith_kernel::paths::process_home()));
    if let Err(e) = daemon.ready(std::time::Duration::from_secs(120)) {
        eprintln!("{e}\nrecovery: {}", e.recovery());
        return 1;
    }
    println!("ready");
    let _ = std::io::stdout().flush();
    let mut sink = Vec::new();
    let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
    let served = daemon.served();
    daemon.stop();
    println!("served={served}");
    0
}

/// `kith kernel core-status [--json]`: the daemon, its socket, the holder, and when there is no core the verb that
/// recovers it. Reads no database and changes nothing.
/// The running core daemon's pid, from its status (no database read). None when there is no core.
pub fn daemon_pid() -> Option<u32> {
    let status = kith_core::status(&kernel::folders(&kith_kernel::paths::process_home()));
    status["daemon"]["pid"].as_u64().and_then(|p| u32::try_from(p).ok())
}

pub fn print_status(json: bool) {
    let status = kith_core::status(&kernel::folders(&kith_kernel::paths::process_home()));
    if json {
        println!("{status}");
        return;
    }
    let text = |v: &Value| v.as_str().unwrap_or("-").to_owned();
    println!("core:   {} ({})", text(&status["core"]["state"]), text(&status["core"]["note"]));
    if status["daemon"]["running"] == true {
        println!(
            "daemon: pid {}, generation {}, socket {}",
            status["daemon"]["pid"],
            status["daemon"]["generation"],
            text(&status["daemon"]["socket"])
        );
    }
    if status["holder"].is_object() {
        println!(
            "holder: {} (instance {}, tied to starter: {})",
            text(&status["holder"]["state"]),
            text(&status["holder"]["instance"]),
            status["holder"]["tied_to_starter"]
        );
    }
    if status["claims"].is_object() {
        let n = |k: &str| status["claims"][k].as_i64().unwrap_or(0);
        println!(
            "claims: {} claimed, {} running, {} ending (stopped, process group not yet gone)",
            n("claimed"),
            n("running"),
            n("ending")
        );
        if n("held_by_group") > 0 {
            println!(
                "claims held only by a live process group: {} (a background job keeps the conversation)",
                n("held_by_group")
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The person sees one sentence for a core that is down, not the daemon's own detail.
    #[test]
    fn a_core_that_is_down_reads_as_one_sentence_to_the_person() {
        let said = secrets::refused(anyhow::anyhow!("the core is not running (no socket)")).to_string();
        assert_eq!(
            said,
            "Kith's core isn't running on your Mac. Run `kith doctor` to see why, then try again. Nothing was changed."
        );
    }

    /// A `busy` is not the core's rules saying no: it fails closed as "core down" (nothing sent), never as a definite refusal.
    #[test]
    fn a_busy_core_is_down_and_not_a_refusal() {
        let busy = kith_core::Reached::Refused(kith_core::Error::Busy("lock held; nothing ran".into()));
        match answer_of(busy) {
            Answer::Down { why, lost } => assert!(why.contains("lock held") && !lost),
            _ => panic!("busy must not be a refusal"),
        }
        let said = kith_core::Reached::Refused(kith_core::Error::NotAllowed("no".into()));
        assert!(matches!(answer_of(said), Answer::Refused(_)));
    }

    /// The lists are written by hand; a routed method missing from one would only show on a switched Mac.
    #[test]
    fn every_routed_read_is_on_core_call_and_the_embedded_reads() {
        for m in ROUTED_READS {
            assert!(CORE_CALL_METHODS.contains(m), "{m} is not on CORE_CALL_METHODS");
            #[cfg(unix)]
            assert!(kith_core::EMBEDDED_READS.contains(m), "{m} is not on EMBEDDED_READS");
        }
    }

    /// A card write that no embedded core may run, and that the host's door marks: the router's writes widen access.
    #[test]
    fn every_routed_write_is_on_core_call_and_never_embedded() {
        for m in ROUTED_WRITES {
            assert!(CORE_CALL_METHODS.contains(m), "{m} is not on CORE_CALL_METHODS");
            #[cfg(unix)]
            assert!(!kith_core::embedded(m), "{m} must not run without the daemon");
        }
        assert!(!ROUTED_READS.iter().any(|m| ROUTED_WRITES.contains(m)));
        for m in DAEMON_ONLY_READS {
            assert!(CORE_CALL_METHODS.contains(m), "{m} is not on CORE_CALL_METHODS");
            #[cfg(unix)]
            assert!(!kith_core::embedded(m), "{m} must not run without the daemon");
        }
    }

    /// A guest door's row (`kernel/lib/kith_door_core.py`) is the daemon's: with no daemon the call is exit 3, which the caller
    /// reads as "no answer", never as a start or a sweep that ran in an embedded core.
    #[test]
    fn the_door_calls_are_on_core_call_and_never_embedded() {
        for m in ["doors.start", "doors.markLive", "doors.end", "doors.sweep"] {
            assert!(CORE_CALL_METHODS.contains(&m), "{m} is not on CORE_CALL_METHODS");
            #[cfg(unix)]
            assert!(!kith_core::embedded(m), "{m} must not run without the daemon");
        }
    }

    /// The wake rows `kith kernel wake` and the terminal exit call (`kernel/lib/kith_wake_core.py`): on `core-call`, and never run by
    /// an embedded core, so with the queue the core's and no daemon the call is exit 3 and nothing was written.
    #[test]
    fn the_wake_calls_are_on_core_call_and_never_embedded() {
        for m in [
            "wake.enqueue",
            "wake.withdraw",
            "wake.withdrawPerson",
            "wake.take",
            "wake.done",
            "wake.back",
            "wake.queueList",
            "wake.queueStatus",
            "wake.wait",
            "wake.released",
        ] {
            assert!(CORE_CALL_METHODS.contains(&m), "{m} is not on CORE_CALL_METHODS");
            #[cfg(unix)]
            assert!(!kith_core::embedded(m), "{m} must not run without the daemon");
        }
    }

    /// Every `people.*` method kith-auth sends through the host (a literal first argument of `core_ask`, `core_write` or
    /// `core_write_try`, or the third of `commit`) must be one core-call reaches. A missing one only shows on a switched Mac,
    /// as "is not one of ..." the first time someone removes a connector.
    #[test]
    fn every_method_kith_auth_sends_is_on_core_call() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../kernel/bin/kith-auth"))
            .expect("kernel/bin/kith-auth is readable from the host crate");
        let mut found = std::collections::BTreeSet::new();
        for line in src.lines() {
            let line = line.trim_start();
            if line.starts_with("def ") || line.starts_with('#') {
                continue;
            }
            for helper in ["core_ask(", "core_write(", "core_write_try(", "commit("] {
                let mut rest = line;
                while let Some(at) = rest.find(helper) {
                    rest = &rest[at + helper.len()..];
                    let arg = if helper == "commit(" { rest.splitn(3, ',').nth(2).unwrap_or("") } else { rest };
                    let arg = arg.trim_start();
                    if let Some(q) = arg.chars().next().filter(|c| *c == '\'' || *c == '"')
                        && let Some(name) = arg[1..].split(q).next().filter(|n| n.starts_with("people."))
                    {
                        found.insert(name.to_owned());
                    }
                }
            }
        }
        assert!(found.len() >= 10, "found only {found:?}: kith-auth changed shape, fix this parse");
        assert!(found.contains("people.secretClose"), "the parse lost a known call: {found:?}");
        for m in &found {
            assert!(CORE_CALL_METHODS.contains(&m.as_str()), "kith-auth sends {m}, which is not on CORE_CALL_METHODS");
        }
    }

    fn args(line: &str) -> Vec<OsString> {
        std::iter::once("kith serve").chain(line.split(' ')).map(OsString::from).collect()
    }

    #[cfg(unix)]
    #[test]
    fn the_host_calls_the_lease_writes_on_its_own_proof_and_the_owner_connection_cannot() {
        let home = std::env::temp_dir().join(format!("kcf-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&home).expect("home");
        let f = kernel::folders(&home);
        let machine = f.machine.clone();
        let daemon = serve_for_test(&f);
        // The ordinary (owner) connection is refused the write; the host's own proof is not.
        assert_eq!(ask(&f, "syncLease.link", &json!({})), None);
        assert_eq!(call_as_host(&f, "syncLease.link", &json!({})), Some(json!({"cloud": "linked"})));
        assert_eq!(ask(&f, "syncLease.status", &json!({})).expect("owner reads")["cloud"], "linked");
        // And the host's connection reads nothing of the owner's.
        assert_eq!(call_as_host(&f, "syncLease.status", &json!({})), None);
        // The secret is in no file of the core folder.
        assert!(!machine.join("core/host.token").exists());
        daemon.stop();
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn only_changed_and_drop_are_sent_twice() {
        for (row, twice) in [
            ("syncLease.changed", true),
            ("syncLease.drop", true),
            ("syncLease.link", false),
            ("syncLease.unlink", false),
            ("syncLease.pulled", false),
            ("syncLease.renew", false),
            ("secrets.get", false),
        ] {
            assert_eq!(host_row_is_repeatable(row), twice, "{row}");
        }
    }

    /// A short folder: a Unix socket path holds about a hundred bytes.
    #[cfg(unix)]
    fn machine_paths(tag: &str) -> Paths {
        let home = PathBuf::from("/tmp").join(format!("kcf-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("kith")).expect("home");
        let home = home.canonicalize().expect("canonical");
        let kith_home = home.join("kith");
        let lookup = move |k: &str| (k == "KITH_HOME").then(|| kith_home.to_string_lossy().into_owned());
        kith_kernel::paths::paths(&home, &home.join("kith/kernel"), &lookup)
    }

    #[cfg(unix)]
    fn who(person: &str) -> RunWho<'_> {
        RunWho {
            person,
            agent: "echo",
            conversation: "run:g:3:sam:t1",
            room: Some("g1"),
            project: None,
            members: &[],
            trigger: None,
        }
    }

    /// The host mints through a real core daemon, binds and ends there, is refused for a revoked person, and where no
    /// daemon answers it says so (the caller then gives the run no token).
    #[cfg(unix)]
    #[test]
    fn the_host_mints_through_a_real_daemon_and_gets_no_token_when_there_is_none() {
        let paths = machine_paths("mint");
        // Nothing listens yet.
        assert!(matches!(mint_run_in(&paths, &who("sam")), Minted::Unavailable));

        let daemon = kith_core::Daemon::spawn(&paths);
        daemon.ready(std::time::Duration::from_secs(20)).expect("serving");
        let owner = |method: &str, params: Value| match kith_core::reach(&paths, method, &params, false) {
            kith_core::Reached::Answered(v) => v,
            other => panic!("{method}: {other:?}"),
        };
        owner("people.addPerson", json!({"id": "sam"}));

        let Minted::Run(run) = mint_run_in(&paths, &who("sam")) else { panic!("the daemon mints") };
        assert!(run.socket.ends_with("run.sock"), "{:?}", run.socket);
        assert!(run.socket.exists(), "the core's run socket is there");
        assert_eq!(run.token.len(), 64);
        assert!(!format!("{run:?}").contains(&run.token), "Debug keeps the token out");
        let run_id = run.run_id.clone();
        // A grant over it: the run's environment names the core's socket, bind goes to the core, drop ends the token.
        let socket = run.socket.clone();
        let grant = crate::runauth::RunGrant::from_core(run);
        let env = grant.env(Path::new("/the/host.sock"));
        assert_eq!(env[0].0, crate::runauth::TOKEN_ENV);
        assert_eq!(env[1], (crate::runauth::CORE_SOCKET_ENV.to_owned(), socket.to_string_lossy().into_owned()));
        assert_eq!(
            env[2],
            (crate::runauth::SOCKET_ENV.to_owned(), "/the/host.sock".to_owned()),
            "cards stay on host.sock"
        );
        // The host asks the core who the token is: from the run's own process only, with the identity it was minted with.
        let token = env[0].1.clone();
        assert_eq!(owner("run.bind", json!({"runId": run_id, "pid": std::process::id()}))["bound"], true);
        let me = resolve_run_in(&paths, &token, std::process::id()).expect("the core knows the token");
        assert_eq!((me.person.as_str(), me.agent.as_str(), me.room.as_deref()), ("sam", "echo", Some("g1")));
        assert_eq!(me.session, "run:g:3:sam:t1");
        assert!(resolve_run_in(&paths, "not-a-token", std::process::id()).is_none());
        assert!(resolve_run_in(&paths, &token, 1).is_none(), "init is not below the run");
        drop(grant);
        // The end is detached: it lands a moment after the drop.
        let begun = std::time::Instant::now();
        while resolve_run_in(&paths, &token, std::process::id()).is_some() && begun.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(resolve_run_in(&paths, &token, std::process::id()).is_none(), "an ended run is nobody");
        assert_eq!(owner("run.end", json!({"runId": run_id}))["ended"], false, "the grant ended it on drop");

        // A revoked person gets no token, and that is not "no daemon".
        owner("people.suspend", json!({"id": "sam"}));
        assert!(matches!(mint_run_in(&paths, &who("sam")), Minted::Refused));
        owner("people.undo", json!({"id": "sam"}));
        assert!(matches!(mint_run_in(&paths, &who("sam")), Minted::Run(_)));

        daemon.stop();
        assert!(matches!(mint_run_in(&paths, &who("sam")), Minted::Unavailable), "a stopped daemon is unavailable");
        let _ = std::fs::remove_dir_all(paths.home.parent().unwrap_or(&paths.home));
    }

    #[test]
    fn only_rows_the_daemon_answers_are_asked() {
        // Nothing listens in a test, so a verb it would ask for comes back declined, like any other; the point is that
        // these lines parse to the rows the daemon is asked for and the rest never leave the process.
        for (line, row) in
            [("paths --json", "paths"), ("kernel paths --sh", "paths"), ("kernel version", "kernel.version")]
        {
            let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
            assert_eq!(kith_api::cli::parse_argv(&words).expect("parses").method.name, row);
        }
        // `kernel version` is the router's per-binary question: never the daemon's to answer.
        for line in [
            "kernel version",
            "kernel engines --json",
            "kernel launch prompt echo",
            "ls --json",
            "frobnicate",
            "paths --bogus",
        ] {
            assert_eq!(try_cli(&args(line)), None, "{line}");
        }
    }

    fn short_folders(tag: &str) -> Paths {
        // A Unix socket path holds about a hundred bytes, so not the long per-user temp folder.
        let p = PathBuf::from("/tmp").join(format!("kfs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("folder");
        Paths {
            home: p.clone(),
            state: p.clone(),
            agents: p.clone(),
            home_real: p.clone(),
            state_real: p.clone(),
            agents_real: p.clone(),
            machine: p.clone(),
            secrets: p.clone(),
            logs: p.clone(),
            cache: p.clone(),
            store: p,
        }
    }

    /// The vault's own door to a real daemon: the rows that need no key answer, a refusal arrives as an error, and no
    /// daemon is one fast error rather than a wait. (Rows that need the key are tested in the core with a stand-in key
    /// store, as the host may not pick one.)
    #[cfg(unix)]
    #[test]
    fn secrets_call_reaches_a_real_daemon_and_fails_fast_without_one() {
        let folders = short_folders("sc");
        let none = std::time::Instant::now();
        let err = secrets_call_at(&folders, "secrets.has", &json!({"name": "a"}), std::time::Duration::ZERO)
            .expect_err("no daemon yet");
        assert!(format!("{err:#}").contains("core is not running"), "{err:#}");
        assert!(none.elapsed() < std::time::Duration::from_secs(5));

        let daemon = serve_for_test(&folders);
        let wait = std::time::Duration::from_secs(5);
        assert_eq!(secrets_call_at(&folders, "secrets.has", &json!({"name": "a"}), wait).expect("has")["has"], false);
        assert_eq!(
            secrets_call_at(&folders, "secrets.delete", &json!({"name": "a"}), wait).expect("delete")["deleted"],
            false
        );
        let bad = secrets_call_at(&folders, "secrets.has", &json!({}), wait);
        assert!(bad.is_err(), "missing params are refused: {bad:?}");
        daemon.stop();
        let _ = std::fs::remove_dir_all(&folders.home);
    }

    /// The vault's typed client refuses with the one core-down sentence when no daemon is up (a write goes through `core_front`
    /// and stores nothing).
    #[cfg(unix)]
    #[test]
    fn secrets_client_refuses_without_a_daemon() {
        let folders = short_folders("sn");
        let err =
            secrets_call_at(&folders, "secrets.put", &json!({"name": "a", "value": "v"}), std::time::Duration::ZERO)
                .map_err(secrets::refused)
                .expect_err("no daemon");
        let text = format!("{err:#}");
        assert!(
            text.contains("isn't running") && text.contains("kith doctor") && text.contains("Nothing was changed"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&folders.home);
    }

    /// M2-18a host-start guard: a core that has not imported auth.json does not open the authority gate, so
    /// `KITH_CORE_AUTHORITY=1` alone leaves the host on kith-auth (and says why); no core at all is the same.
    #[cfg(unix)]
    #[test]
    fn the_authority_gate_stays_closed_for_a_core_without_the_switch() {
        let folders = short_folders("ag");
        let (open, why) = crate::api::authority::read_gate(
            call_as_host(&folders, "cutover.mayServe", &json!({"module": "authority"})).as_ref(),
        );
        assert!(!open && why.is_some_and(|w| w.contains("did not answer")), "no daemon");
        let daemon = serve_for_test(&folders);
        let answer = call_as_host(&folders, "cutover.mayServe", &json!({"module": "authority"}))
            .expect("the daemon answers the host");
        assert_eq!(answer["ok"], false, "{answer}");
        let (open, why) = crate::api::authority::read_gate(Some(&answer));
        assert!(!open && why.is_some_and(|w| w.contains("staying on kith-auth")));
        daemon.stop();
        let _ = std::fs::remove_dir_all(&folders.home);
    }

    /// The bot-start question: a core that is starting is waited for, a core that is down is an error (never "no"),
    /// and a computer with no core database has nothing sealed.
    #[cfg(unix)]
    #[test]
    fn secrets_has_waits_for_a_starting_core_and_fails_loudly_for_a_down_one() {
        let folders = short_folders("sh");
        let none = std::time::Duration::from_millis(300);
        // No core database yet: nothing was ever sealed, and nobody waits.
        let t = std::time::Instant::now();
        assert!(!secrets_has_at(&folders, "a", std::time::Duration::from_secs(10)).expect("no core"));
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        // A core database but no daemon: down, and a loud error.
        serve_for_test(&folders).stop();
        let err = secrets_has_at(&folders, "a", none).expect_err("down is not 'no'");
        assert!(format!("{err:#}").contains("core is not running"), "{err:#}");
        // A daemon that comes up while the caller waits.
        let starting = folders.clone();
        let late = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            serve_for_test(&starting)
        });
        let t = std::time::Instant::now();
        assert!(!secrets_has_at(&folders, "a", std::time::Duration::from_secs(10)).expect("waits"));
        assert!(t.elapsed() >= std::time::Duration::from_millis(500));
        late.join().expect("daemon").stop();
        let _ = std::fs::remove_dir_all(&folders.home);
    }

    #[test]
    fn the_caller_view_carries_home_kernel_and_only_the_variables_paths_reads() {
        let home = PathBuf::from("/h");
        let v = caller_view("paths", json!({}), &home).expect("view");
        assert_eq!(v["home"], "/h");
        assert!(v["kernel"].is_string());
        for k in v["env"].as_object().expect("env").keys() {
            assert!(PATHS_VARS.contains(&k.as_str()), "{k}");
        }
        // The kernel the caller named stays; other methods get nothing added.
        assert_eq!(caller_view("paths", json!({"kernel": "/k"}), &home).expect("view")["kernel"], "/k");
        assert_eq!(caller_view("kernel.version", json!({}), &home), Some(json!({})));
    }

    #[cfg(unix)]
    #[test]
    fn a_variable_that_is_not_utf8_does_not_stop_the_caller_view() {
        use std::os::unix::ffi::OsStringExt as _;
        // The old std::env::vars() panicked on any such variable, whatever its name. The variable is the child
        // process's environment, so this process never calls the unsafe `set_var`.
        if std::env::var_os("KITH_TEST_CHILD").is_none() {
            let out = std::process::Command::new(std::env::current_exe().expect("test exe"))
                .args(["--exact", "core_front::tests::a_variable_that_is_not_utf8_does_not_stop_the_caller_view"])
                .env("KITH_TEST_CHILD", "1")
                .env("KITH_STATE", OsString::from_vec(vec![0xff, 0xfe]))
                .output()
                .expect("child runs");
            assert!(
                out.status.success(),
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }
        let v = caller_view("paths", json!({}), &PathBuf::from("/h")).expect("view");
        // The one paths reads is skipped, not sent mangled.
        assert!(v["env"].as_object().expect("env").get("KITH_STATE").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_home_that_is_not_utf8_is_not_sent_so_the_verb_runs_embedded() {
        use std::os::unix::ffi::OsStringExt as _;
        let home = PathBuf::from(OsString::from_vec(vec![b'/', 0xff, 0xfe]));
        assert_eq!(caller_view("paths", json!({}), &home), None);
    }

    #[test]
    fn an_answer_prints_as_the_embedded_verb_does() {
        let p = Paths {
            home: "/h".into(),
            state: "/s".into(),
            agents: "/a".into(),
            home_real: "/h".into(),
            state_real: "/s".into(),
            agents_real: "/a".into(),
            machine: "/m".into(),
            secrets: "/x".into(),
            logs: "/l".into(),
            cache: "/c".into(),
            store: "/t".into(),
        };
        let answer: Value = serde_json::from_str(&p.json()).expect("json");
        assert_eq!(folders_from(&answer), Some(p));
        assert_eq!(folders_from(&json!({"KITH_HOME": "/h"})), None, "a partial answer is not printed");
    }
}
