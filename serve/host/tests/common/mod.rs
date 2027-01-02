//! Shared by the end-to-end tests.

pub mod host;

use std::path::Path;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Stdio;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// The host's machine state for `home`. The core's owner socket lives under it, and a Unix socket path holds about a
/// hundred bytes, which a macOS temporary home alone exceeds: the vault reaches the secrets envelope through that
/// socket, so the folder is a short one in /tmp, the same for the same home (a restarted host finds its state).
fn machine_state(home: &Path) -> std::path::PathBuf {
    #[cfg(unix)]
    {
        use std::hash::{Hash as _, Hasher as _};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        home.hash(&mut hash);
        std::path::PathBuf::from("/tmp").join(format!("ks-{:x}", hash.finish()))
    }
    #[cfg(not(unix))]
    {
        home.join("machine-state")
    }
}

/// A test that picks its own `KITH_STATE` gets it through a short path in /tmp (a link to it), for the reason
/// `machine_state` is short: the core binds its owner socket under it, and a socket path of a macOS temporary folder is
/// too long to bind. Without the core the vault refuses (secrets need it), and a bot that reads a saved key cannot start.
fn short_link(state: &str) -> String {
    #[cfg(unix)]
    {
        use std::hash::{Hash as _, Hasher as _};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        state.hash(&mut hash);
        let link = std::path::PathBuf::from("/tmp").join(format!("ks-{:x}", hash.finish()));
        let _ = std::fs::create_dir_all(state);
        let _ = std::fs::remove_file(&link);
        if std::os::unix::fs::symlink(state, &link).is_ok() {
            return link.to_string_lossy().into_owned();
        }
    }
    state.to_owned()
}

fn key_account(home: &Path) -> String {
    format!("test-{}", machine_state(home).display().to_string().replace('/', "-"))
}

/// Removes the core's key store item a test home's hosts sealed under, once the test's home is going away. Not on every
/// `stop`: a restarted host (same home, same account) must find the key the first one made, or it cannot open what it
/// sealed. Without this the item stays in the login keychain of the machine that ran the tests.
#[allow(dead_code)]
pub fn forget_home(home: &Path) {
    let _ = std::fs::remove_dir_all(agents_dir(home));
    let _ = std::fs::remove_dir_all(kith_home_dir(home));
    let _ = std::fs::remove_dir_all(codex_home_dir(home));
    // Best effort; the service name is the core's (secrets/keystore.rs).
    let account = key_account(home);
    #[cfg(target_os = "macos")]
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", "dev.kith.core.secrets", "-a", &account])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(target_os = "linux")]
    let _ = Command::new("secret-tool")
        .args(["clear", "service", "dev.kith.core.secrets", "account", &account])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = account;
    #[cfg(windows)]
    end_holders_of(home);
}

/// Windows: `stop` ends the host and its core but, by the architect's rule (decisions.md, 2026-11-27), never the core's own
/// holder: it is built to outlive its starter (it breaks out of the starter's job) and leaves by itself once idle, after
/// 120 s, as on the Mac. A test home is gone long before that, and a holder left running
/// keeps `target\debug\kith-holder.exe` open, and cargo cannot replace it later in the job ("Access is denied"). Ends
/// the holders whose command line names this test home (the core starts them with `--dir <home>\...`). Matches on the
/// home's folder name (`kith-e2e-<uuid>`), not its full path: the runner's temp dir is spelled `RUNNER~1` in the holder's
/// command line and `runneradmin` in `temp_dir()` (CI run 45760700610 left four holders this way).
/// The match is `-like`: Windows PowerShell 5 binds `IndexOf(string, 'OrdinalIgnoreCase')` to the `(string, int)`
/// overload and throws, which left the holders alive (CI run 45763082454, kith-forget log).
#[cfg(windows)]
fn end_holders_of(home: &Path) {
    use std::os::windows::process::CommandExt as _;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let script = "Get-CimInstance Win32_Process -Filter \"Name='kith-holder.exe'\" \
        | Where-Object { $_.CommandLine -and $_.CommandLine -like ('*' + $env:KITH_TEST_HOME + '*') } \
        | ForEach-Object { taskkill /F /T /PID $_.ProcessId | Out-Null }";
    let _ = Command::new(Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("KITH_TEST_HOME", home.file_name().unwrap_or_default())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Runs `kith-serve serve` for `home` until it answers: the process and its base URL. A port
/// picked here is only free for a moment; when something else takes it before the host binds, the
/// host exits and this starts it again on another one.
#[allow(dead_code)]
pub async fn serve(home: &Path) -> (Child, String) {
    serve_env(home, &[]).await
}

/// Kills the host it holds when dropped: a panic or failed assert before the caller owns the child (it never
/// answered `/health`, the channels guard failed) must not leave a host running, connected to real bots.
struct Reaper(Option<Child>);

impl Drop for Reaper {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Where the kith agents of the test host `home` live: a folder beside the host's data folder, not in it (a folder
/// inside the host's data is its secrets, and a run may not send those).
#[allow(dead_code)]
pub fn agents_dir(home: &Path) -> std::path::PathBuf {
    let mut name = home.file_name().unwrap_or_default().to_os_string();
    name.push("-agents");
    home.with_file_name(name)
}

/// The Kith folder (`KITH_HOME`) and Codex's folder (`CODEX_HOME`) of the test host `home`: beside its data folder, as
/// [`agents_dir`] is. Never `~/kith` or `~/.codex` of the machine that runs the test, which a live install fills (an agent
/// called `house` of its own, a Codex account at 95%).
#[allow(dead_code)]
pub fn kith_home_dir(home: &Path) -> std::path::PathBuf {
    sibling(home, "-kith")
}

#[allow(dead_code)]
pub fn codex_home_dir(home: &Path) -> std::path::PathBuf {
    sibling(home, "-codex")
}

fn sibling(home: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = home.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    home.with_file_name(name)
}

/// The folder variables every test host gets unless the test passes its own: the Kith folder, its agents folder (the core
/// reads `agent.md` there) and Codex's folder. `KITH_AGENTS` is left to follow a `KITH_HOME` the test passes.
/// What the machine's shell may hold is cleared where the host is started (`serve_with`).
pub fn isolated_env(home: &Path, env: &[(&str, &str)]) -> Vec<(&'static str, String)> {
    let has = |name: &str| env.iter().any(|(k, _)| *k == name);
    let kith = kith_home_dir(home);
    let mut out = vec![("CODEX_HOME", codex_home_dir(home).to_string_lossy().into_owned())];
    if !has("KITH_HOME") {
        out.push(("KITH_HOME", kith.to_string_lossy().into_owned()));
        if !has("KITH_AGENTS") {
            out.push(("KITH_AGENTS", kith.join("agents").to_string_lossy().into_owned()));
        }
    }
    out
}

/// The variables that make a test host's kernel `tests/fixtures/kernel_agents.py`: it lists the folders of
/// [`agents_dir`] as kith agents, and each starts on the scripted ACP agent its `acp` file names (see
/// `host::Host::agent`). One-bot-model C5: every bot of a test is a kith agent.
#[allow(dead_code)]
pub fn agents_env(home: &Path) -> Vec<(&'static str, String)> {
    let agents = agents_dir(home);
    std::fs::create_dir_all(&agents).expect("the agents' folder");
    let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let agents_text = agents.to_string_lossy().into_owned();
    let acp = format!("{} '{}'", python_agent(&fixtures.join("acp_dispatch.py")), agents_text);
    vec![
        ("KITH_KERNEL_BIN", fixtures.join("kernel_agents.py").to_string_lossy().into_owned()),
        ("STUB_AGENTS_HOME", agents_text),
        ("KITH_SERVE_HQ_ACP_COMMAND", acp),
    ]
}

/// A kith agent `name` on the scripted ACP agent `tests/fixtures/<fixture>` with `args` for a host started with
/// [`agents_env`]: writes its folder, has the host sync, and returns the id of its bot (messages are not tasks).
#[allow(dead_code)]
pub async fn agent_bot(base: &str, token: &str, home: &Path, name: &str, fixture: &str, args: &str) -> String {
    let script = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
    let dir = agents_dir(home).join(name);
    std::fs::create_dir_all(&dir).expect("the agent's folder");
    std::fs::write(dir.join("acp"), format!("{} {args}", python_agent(&script))).expect("the agent's command");
    let post = |method: &'static str, body: serde_json::Value| async move {
        let res = reqwest::Client::new()
            .post(format!("{base}/api/{method}"))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .expect(method);
        let ok = res.status().is_success();
        let body: serde_json::Value = res.json().await.expect(method);
        assert!(ok, "{method} failed: {body}");
        body
    };
    post("syncHqBots", serde_json::json!({})).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let seen = snapshot(base, token).await;
        if let Some(bot) = seen["bots"].as_array().into_iter().flatten().find(|b| b["hqAgent"] == name) {
            let id = bot["id"].as_str().expect("a bot id").to_owned();
            post("updateBot", serde_json::json!({"id": id, "tasks": false})).await;
            return id;
        }
        assert!(Instant::now() < deadline, "the agent {name} never got a bot");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// [`serve`] with extra environment variables for the host.
pub async fn serve_env(home: &Path, env: &[(&str, &str)]) -> (Child, String) {
    serve_with(home, &[], env).await
}

/// [`serve_env`] with `extra` arguments after `serve --bind .. --port ..` (`--supervise`).
#[allow(dead_code)]
pub async fn serve_with(home: &Path, extra: &[&str], env: &[(&str, &str)]) -> (Child, String) {
    // Longer than `QUICK_START`, so a slow start fails there, with its phases, and not here.
    let deadline = Instant::now() + Duration::from_secs(60);
    // The host's log, appended across restarts: a start that is too slow shows where it spent its time.
    let log_path = host_log(home);
    loop {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).expect("the host's log file");
        let port = std::net::TcpListener::bind("127.0.0.1:0").expect("free port").local_addr().expect("port").port();
        let base = format!("http://127.0.0.1:{port}");
        let mut child = Reaper(Some(
            Command::new(env!("CARGO_BIN_EXE_kith-serve"))
                .args(["serve", "--bind", "127.0.0.1", "--port", &port.to_string()])
                .args(extra)
                .env("KITH_SERVE_HOME", home)
                .env("KITH_SERVE_CLOUD", "off")
                // Never the hq on this computer: a test that wants one passes its own `KITH_KERNEL_BIN`.
                .env("KITH_KERNEL_BIN", "")
                .env("HQ_BIN", "")
                // The test machine's memory and a two-agent limit must not hold a test back (see `gate_e2e`).
                // Never this computer's state: the fake agents share a session id, and turn claims and terminal
                // registries live under it. An explicit folder inside the test's home.
                .env("KITH_STATE", machine_state(home))
                // Never the folders of a live install on the machine that runs the test, nor what its shell holds.
                .env_remove("KITH_KERNEL")
                .env_remove("HQ_KERNEL")
                .env_remove("KITH_MACHINE")
                .env_remove("HQ_MACHINE")
                .env_remove("HQ_STATE")
                .env_remove("HQ_HOME")
                .env_remove("HQ_AGENTS")
                .env_remove("KITH_HOME")
                .env_remove("KITH_AGENTS")
                .envs(isolated_env(home, env))
                // Never Kai's real master key item: a debug core reads this account name instead (see core keystore.rs).
                .env("KITH_SECRETS_KEYSTORE_ACCOUNT", key_account(home))
                .env("CLAUDE_CONFIG_DIR", home.join("claude-config"))
                .env("KITH_SERVE_MAX_RUNNING_AGENTS", "64")
                .env("KITH_SERVE_MIN_FREE_MEMORY_PERCENT", "0")
                .env("KITH_SERVE_MAX_SWAP_USED_GB", "0")
                .envs(env.iter().map(|(k, v)| (*k, if *k == "KITH_STATE" { short_link(v) } else { (*v).to_owned() })))
                // The log goes to stdout (tracing's default), a panic to stderr: both to the file.
                .stdout(log.try_clone().expect("the host's log file"))
                .stderr(log)
                .spawn()
                .expect("start the host"),
        ));
        while child.0.as_mut().unwrap().try_wait().expect("host state").is_none() {
            if answered_by(home, &base).await {
                // A temporary home never runs the real bots' channels (unless a test opts in).
                if !env.iter().any(|(k, _)| *k == "KITH_SERVE_CHANNELS") {
                    assert_channels_off(&base).await;
                }
                assert_quick_start(&log_path, env);
                let child = child.0.take().unwrap();
                #[cfg(windows)]
                HOSTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((child.id(), home.to_owned()));
                return (child, base);
            }
            assert!(Instant::now() < deadline, "host didn't start{}", log_tail(&log_path));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(Instant::now() < deadline, "host didn't start{}", log_tail(&log_path));
    }
}

/// Where a test host's output goes: beside its machine state (short; in /tmp on Unix, in the home's `machine-state`
/// folder elsewhere), not among the files a test reads.
fn host_log(home: &Path) -> std::path::PathBuf {
    let dir = machine_state(home);
    let _ = std::fs::create_dir_all(&dir);
    dir.join("host-output.log")
}

/// The end of the log of the test host of `home`, for a test with its own `Host`.
#[allow(dead_code)]
pub fn host_log_tail(home: &Path) -> String {
    log_tail(&host_log(home))
}

/// The end of the core's own log (`core.log`) of the test host of `home`, for a failure message: whether its daemon was
/// serving, and when. The core runs inside the host but writes this file itself, in the logs folder of its `KITH_STATE`
/// (`state` when the test passed its own), so none of it is in the host's log. Its lines start with the Unix second.
fn core_log_tail(home: &Path, state: Option<&str>) -> String {
    let path = state.map_or_else(|| machine_state(home), std::path::PathBuf::from).join("logs/core.log");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let lines: Vec<&str> = text.lines().collect();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let tail = lines[lines.len().saturating_sub(40)..].join("\n");
            format!("; the core's log ({}, read at unix={now}):\n{tail}", path.display())
        }
        Err(e) => format!("; the core's log ({}) can't be read: {e}", path.display()),
    }
}

/// The end of the host's log, for a failure message.
fn log_tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    format!("; the host's log ({}):\n{}", path.display(), lines[lines.len().saturating_sub(40)..].join("\n"))
}

/// How long a test host may spend in its own start-up (from `serve` to listening, less the wait for the host lock). A
/// healthy one takes about a second; a start that does more (a hash of the whole debug binary, a wait on the core) is a
/// bug, and it fails here with the phases instead of as a flaky "host didn't start" under load.
///
/// 30 s, not 10: on a saturated CI runner (the same run's other tests took 5 times their usual time) hosts took 10.2 and
/// 10.4 s, the whole excess between the "start-up" line and the identity's creation, which is only the store's open (SQLite
/// fsyncs on a busy disk), the token file and the identity file. Those are disk waits, not a regression of the host, so the
/// budget leaves room for them and still fails a start that waits on something else.
const QUICK_START: Duration = Duration::from_secs(30);

/// The host's own start-up time, from its last `start-up` and `kith-serve listening` lines, is under [`QUICK_START`]. A
/// host that logged no such line fails too (the guard must not turn itself off), unless `RUST_LOG` chose what it logs.
fn assert_quick_start(path: &Path, env: &[(&str, &str)]) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let field = |marker: &str, name: &str| -> Option<u64> {
        let line = strip_ansi(text.lines().rev().find(|l| l.contains(marker))?);
        line.split_whitespace().find_map(|w| w.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
    };
    let (Some(total), Some(lock)) =
        (field("kith-serve listening", "start_up_ms"), field("start-up: the host lock", "lock_ms"))
    else {
        let filtered = std::env::var_os("RUST_LOG").is_some() || env.iter().any(|(k, _)| *k == "RUST_LOG");
        assert!(filtered, "the host logged no start-up time{}", log_tail(path));
        return;
    };
    let ms = total.saturating_sub(lock);
    assert!(
        Duration::from_millis(ms) < QUICK_START,
        "the host took {ms} ms to start, not counting {lock} ms for the host lock (at most {} s){}",
        QUICK_START.as_secs(),
        log_tail(path)
    );
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether the host answering at `base` is the one for `home`. `/health` alone is not proof: another
/// test's host may have taken the port between the pick and our bind, so ours exits while theirs
/// answers. Theirs has another token, so a call with this home's token gets a 401 from it. Ours
/// writes the token file before it listens, so no file yet means no answer from ours either, on
/// first start and on a restart (whose old file holds the same token) alike.
async fn answered_by(home: &Path, base: &str) -> bool {
    let Ok(token) = std::fs::read_to_string(home.join("token")) else { return false };
    let token = token.trim();
    if token.is_empty() {
        return false;
    }
    // An unknown method is rejected after the token check and does nothing else.
    match reqwest::Client::new().post(format!("{base}/api/probe-whose-host")).bearer_auth(token).send().await {
        Ok(res) => res.status() != reqwest::StatusCode::UNAUTHORIZED,
        Err(_) => false,
    }
}

/// The host's token file, once it is there: the host writes it independently of answering
/// `/health`, and `std::fs::write` truncates first, so a read can see no file or an empty one.
#[allow(dead_code)]
pub fn read_token(home: &Path) -> String {
    let path = home.join("token");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(t) = std::fs::read_to_string(&path)
            && !t.trim().is_empty()
        {
            return t;
        }
        assert!(Instant::now() < deadline, "the host never wrote its token file {}", path.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The host decides about channels in the background after it listens: waits for `/health` to say they are off.
async fn assert_channels_off(base: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let health: serde_json::Value = reqwest::get(format!("{base}/health")).await.unwrap().json().await.unwrap();
        let channels = &health["channels"];
        assert!(
            channels["connections"].as_array().is_none_or(Vec::is_empty),
            "a test host connected to channels: {channels}"
        );
        if channels["off"] == "temporary home" {
            return;
        }
        assert!(Instant::now() < deadline, "a temporary home didn't turn channels off: {channels}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Stops a test host the way launchd does (SIGTERM), so it shuts down its own
/// children: a SIGKILL would orphan whatever it had running, such as a harness
/// sign-in check (`cursor-agent status` then spins forever). Kills it after 5 s.
pub fn stop(child: &mut Child) {
    stop_process(child);
}

fn stop_process(child: &mut Child) {
    #[cfg(windows)]
    signal_stop_event(child.id());
    #[cfg(not(windows))]
    let _ = Command::new("kill").arg(child.id().to_string()).status();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Windows: the homes of the hosts `serve_with` started, by pid. `stop` has only the child, and the stop event is named
/// for the host's data folder.
#[cfg(windows)]
static HOSTS: std::sync::Mutex<Vec<(u32, std::path::PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// Windows: the stand-in for SIGTERM. Signals the named stop event of the host `pid`, which then leaves the way it does on
/// SIGTERM. A host this file did not start, or one that never made the event, is left to the hard kill after the wait.
#[cfg(windows)]
fn signal_stop_event(pid: u32) {
    // Removed here: the host is going, and a reused pid must not pick this home.
    let mut hosts = HOSTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(at) = hosts.iter().position(|(p, _)| *p == pid) else { return };
    let (_, home) = hosts.remove(at);
    let name = kith_winsys::event::stop_event_name(&home);
    if let Ok(Some(event)) = kith_winsys::event::StopEvent::open(&name) {
        let _ = event.signal();
    }
}

/// Python as the test machine names it.
pub fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

/// The agent command that runs a Python fixture (quoted for `sh -c` / `cmd /c`). UTF-8 mode makes it read the host's
/// UTF-8 the way real agents do: Windows Python reads pipes in the ANSI code page, turning a `”` into a lone surrogate.
pub fn python_agent(script: &Path) -> String {
    let path = script.display().to_string();
    if cfg!(windows) {
        format!("{} -X utf8 -u \"{path}\"", python())
    } else {
        format!("{} -X utf8 -u '{}'", python(), path.replace('\'', "'\\''"))
    }
}

/// What a client holds after the event stream's catch-up: `{"rev", "bots": [...], "entries": [...]}`,
/// the newest row per id. Reads until the stream goes quiet.
pub async fn snapshot(base: &str, token: &str) -> serde_json::Value {
    use futures::StreamExt as _;
    let res = reqwest::Client::new()
        .get(format!("{base}/events?since=0&client=test"))
        .bearer_auth(token)
        .send()
        .await
        .expect("open the event stream");
    let mut body = res.bytes_stream();
    let mut buf = String::new();
    let (mut rev, mut bots, mut entries) = (serde_json::Value::Null, Vec::<serde_json::Value>::new(), Vec::new());
    while let Ok(Some(Ok(chunk))) = tokio::time::timeout(Duration::from_millis(300), body.next()).await {
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find('\n') {
            let line: String = buf.drain(..=i).collect();
            let Some(event) = line
                .trim_end()
                .strip_prefix("data:")
                .and_then(|data| serde_json::from_str::<serde_json::Value>(data.trim_start()).ok())
            else {
                continue;
            };
            let (rows, row) = match event["type"].as_str() {
                Some("hello") => {
                    rev = event["rev"].clone();
                    continue;
                }
                Some("bot") => (&mut bots, event["bot"].clone()),
                Some("entry") => (&mut entries, event["entry"].clone()),
                _ => continue,
            };
            rows.retain(|r| r["id"] != row["id"]);
            rows.push(row);
        }
    }
    serde_json::json!({"rev": rev, "bots": bots, "entries": entries})
}
