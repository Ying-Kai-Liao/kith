#![allow(clippy::unwrap_used)]

use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::run::{self, Ctx, Opts};
use super::status::{self, Outcome};
use super::{Declared, declared, problems};
use crate::lifecycle::proc;
use crate::pkg;
use crate::secrets::{self, Packages, Sandbox, ServeDir};
use crate::threads::os;

const SECRET: &str = "not-a-secret";

/// A throwaway Kith: one agent, `echo`, whose package is snapshotted in the store and pinned, a service `svca` that needs one
/// secret, and the tables granting it.
struct Lab {
    dir: PathBuf,
    ctx: Ctx,
}

impl Lab {
    fn new(name: &str) -> Lab {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kith-steps-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let lab = Lab {
            ctx: lab_ctx(&dir),
            dir,
        };
        lab.write(
            "kernel/services/svca.json",
            &json!({
                "kind": "mcp",
                "secrets": ["TOKEN"],
                "mcp": {"command": "x", "env": {"WHO": "agent-$KITH_AGENT"}}
            })
            .to_string(),
        );
        lab.write("home/.keep", "");
        lab.write("secrets/token.env", &format!("TOKEN={SECRET}\n"));
        lab.tables(true);
        lab.write("agents/echo/role/agent.md", "---\nname: echo\n---\n");
        lab.write("agents/echo/data/.keep", "");
        lab.package("needs: [svca]\nsteps: {svca: tools/touch}\n");
        lab.tool("touch", "#!/bin/sh\necho ran > \"$KITH_HOME/ran\"\n");
        lab.tool("printenv", "#!/bin/sh\nexec /usr/bin/env\n");
        lab.tool(
            "noisy",
            "#!/bin/sh\necho \"token is $TOKEN\"\necho \"$TOKEN\" >&2\n",
        );
        lab.tool("fail", "#!/bin/sh\necho oops\nexit 7\n");
        lab.tool(
            "sleeper",
            "#!/bin/sh\nsleep 300 &\necho $! > \"$KITH_HOME/gc.pid\"\nwait\n",
        );
        lab
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let f = self.dir.join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, text).unwrap();
        f
    }

    /// The tables: `echo` is granted `svca` (profile p1, its secret in a file) or not.
    fn tables(&self, granted: bool) {
        let grants = if granted {
            json!({"echo": {"svca": "p1"}})
        } else {
            json!({})
        };
        let tables = json!({
            "profiles": {"p1": {"TOKEN": format!("env-file:{}#TOKEN", path(&self.dir.join("secrets/token.env")))}},
            "grants": grants,
            "env": {}, "presets": {}, "members": {}, "invites": {}, "retired": {}, "once": {},
            "people": {"kai": {"owner": true, "name": "Kai"}},
        });
        self.write("secrets/auth.json", &tables.to_string());
    }

    /// The pinned snapshot's capabilities.yaml (the working copy's is the same, as after a resolve).
    fn package(&self, caps: &str) {
        self.write("store/echo@v1/capabilities.yaml", caps);
        self.write("store/echo@v1/agent.md", "---\nname: echo\n---\n");
        self.write("agents/echo/role/capabilities.yaml", caps);
        self.write("store/.pointers/echo.pin", "v1\n");
    }

    fn tool(&self, name: &str, body: &str) {
        for rel in [
            format!("store/echo@v1/tools/{name}"),
            format!("agents/echo/role/tools/{name}"),
        ] {
            let f = self.write(&rel, body);
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn steps(&self, line: &str) {
        self.package(&format!("needs: [svca]\nsteps: {{{line}}}\n"));
    }

    fn ran(&self) -> bool {
        self.dir.join("agents/echo/ran").exists()
    }

    #[allow(clippy::unused_self)]
    fn fast(&self) -> Opts {
        Opts {
            deadline: Duration::from_secs(20),
            grace: Duration::from_millis(300),
            min_gap: None,
        }
    }

    /// A pass, once the lock is free. Another test's fork, in this same process, holds every descriptor open for a moment until it
    /// execs; the verb itself is single threaded, so only the tests need to wait.
    fn run(&self, opts: &Opts) -> Vec<status::Row> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let rows = self.pass(opts);
            if rows[0].outcome != Outcome::Busy || Instant::now() > end {
                return rows;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A pass now, whatever holds the lock.
    fn pass(&self, opts: &Opts) -> Vec<status::Row> {
        run::run_agent(&self.ctx, "echo", None, opts)
    }

    fn state(&self) -> PathBuf {
        self.dir.join("state")
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        // a step a test left running goes too
        if let Some(r) = status::read_running(&self.state(), "echo") {
            os::signal_group(r.pgid, os::SIGKILL);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The context of the throwaway Kith in `dir` (a test's broker process opens the parent's lab with it).
fn lab_ctx(dir: &Path) -> Ctx {
    Ctx {
        pkg: pkg::Ctx {
            kernel: dir.join("kernel"),
            agents: dir.join("agents"),
            state: dir.join("state"),
            store: dir.join("store"),
            github: String::new(),
        },
        secrets: secrets::Ctx {
            auth: dir.join("secrets/auth.json"),
            agents: dir.join("agents"),
            kernel: dir.join("kernel"),
            person: None,
            now_ms: 1_800_000_000_000.0,
            sandbox: Sandbox::Fixed(false),
            serve: ServeDir::Fixed(dir.join("serve")),
            packages: Packages::Disk,
        },
        home: dir.join("home"),
        env: HashMap::from([
            ("HOME".to_owned(), path(&dir.join("home"))),
            ("KITH_STATE".to_owned(), path(&dir.join("state"))),
            ("KITH_AGENTS".to_owned(), path(&dir.join("agents"))),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ]),
        user: "tester".to_owned(),
        lang: "C".to_owned(),
    }
}

fn path(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---- the declaration

#[test]
fn a_one_line_map_of_steps_is_read() {
    let d = declared(
        "needs: [notion, treg]\nsteps: {notion: tools/links.py sync --quick, treg: tools/t.sh}\nother: x\n",
    );
    assert_eq!(d.errors, Vec::<String>::new());
    assert_eq!(d.steps.len(), 2);
    assert_eq!(
        (
            d.steps[0].service.as_str(),
            d.steps[0].program.as_str(),
            d.steps[0].args.clone()
        ),
        (
            "notion",
            "tools/links.py",
            vec!["sync".to_owned(), "--quick".to_owned()]
        )
    );
    assert_eq!(
        declared("needs: [a]\n"),
        Declared::default(),
        "no key, no steps"
    );
    assert_eq!(declared("steps: {}\n"), Declared::default());
}

#[test]
fn what_a_step_may_not_be_is_an_error_not_a_guess() {
    let bad = |text: &str| declared(text).errors.join("|");
    assert!(bad("steps: {a: skills/x.py}").contains("under the package's tools/"));
    assert!(bad("steps: {a: /bin/sh}").contains("under the package's tools/"));
    assert!(bad("steps: {a: tools/../x}").contains("under the package's tools/"));
    assert!(bad("steps: {a: tools}").contains("under the package's tools/"));
    assert!(bad("steps: {a: tools/x ${TOKEN}}").contains("not a literal"));
    assert!(bad("steps: {a: tools/x $TOKEN}").contains("not a literal"));
    assert!(bad("steps: {a: tools/x \"q\"}").contains("not a literal"));
    assert!(bad("steps: {a: tools/x go;}").contains("not a literal"));
    assert!(bad("steps: {a: tools/x, a: tools/y}").contains("declared twice"));
    assert!(bad("steps: {tools/x}").contains("SERVICE"));
    assert!(bad("steps:\n  a: tools/x\n").contains("one-line map"));
    assert!(bad("steps: a: tools/x").contains("one-line map"));
}

#[test]
fn the_package_check_refuses_what_the_runner_would() {
    let dir = std::env::temp_dir().join(format!("kith-steps-pkg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools/ok.sh"), "#!/bin/sh\n").unwrap();
    std::fs::write(dir.join("outside"), "x").unwrap();
    std::os::unix::fs::symlink("../outside", dir.join("tools/link")).unwrap();
    let check = |caps: &str, needs: &[&str]| {
        std::fs::write(dir.join("capabilities.yaml"), caps).unwrap();
        let needs: Vec<String> = needs.iter().map(|s| (*s).to_owned()).collect();
        problems(&dir, &needs)
    };
    assert_eq!(
        check("needs: [a]\nsteps: {a: tools/ok.sh go}\n", &["a"]),
        Vec::<String>::new()
    );
    assert!(
        check("needs: [a]\n", &["a"]).is_empty(),
        "an agent with no steps"
    );
    assert_eq!(
        check("needs: [a]\nsteps: {b: tools/ok.sh}\n", &["a"]),
        ["capabilities.yaml steps: b is not in needs:"]
    );
    let gone = check("needs: [a]\nsteps: {a: tools/nope.sh}\n", &["a"]);
    assert_eq!(
        gone,
        ["capabilities.yaml steps: tools/nope.sh is not a file under tools/"]
    );
    let out = check("needs: [a]\nsteps: {a: tools/link}\n", &["a"]);
    assert_eq!(
        out,
        ["capabilities.yaml steps: tools/link is not a file under tools/"],
        "a link out of tools/"
    );
    assert_ne!(
        check("needs: [a]\nsteps: {a: skills/x ${T}}\n", &["a"]),
        Vec::<String>::new()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the runner

#[test]
fn a_granted_step_runs_from_the_snapshot_and_leaves_a_result() {
    let lab = Lab::new("ok");
    let rows = lab.run(&lab.fast());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].outcome, Outcome::Ok, "{:?}", rows[0]);
    assert_eq!(rows[0].version, "v1");
    assert!(
        lab.ran(),
        "the program ran, with the agent's life folder as KITH_HOME"
    );
    let seen = status::report(&lab.state(), Some("echo"), &|_| false);
    assert_eq!(seen["steps"][0]["outcome"], "ok");
    assert_eq!(seen["steps"][0]["service"], "svca");
    assert_eq!(seen["running"], json!([]));
    // gc keeps what a run names; the marker of this pass is gone with it
    assert!(
        !std::fs::read_dir(lab.dir.join("store/echo@v1/.runs"))
            .unwrap()
            .any(|_| true)
    );
}

#[test]
fn the_child_gets_the_fixed_env_and_the_service_s_vars_only() {
    let lab = Lab::new("env");
    lab.steps("svca: tools/printenv");
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Ok, "{row:?}");
    // /bin/sh adds a few of its own on the way to the program
    let shell: BTreeSet<&str> = ["PWD", "SHLVL", "_", "OLDPWD", "__CF_USER_TEXT_ENCODING"].into();
    let keys: BTreeSet<String> = row
        .tail
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, _)| k.to_owned())
        .filter(|k| !shell.contains(k.as_str()))
        .collect();
    let want: BTreeSet<String> = [
        "HOME",
        "USER",
        "LANG",
        "PATH",
        "TMPDIR",
        "KITH_AGENT",
        "KITH_HOME",
        "KITH_STEP",
        "PYTHONNOUSERSITE",
        "PYTHONDONTWRITEBYTECODE",
        "TOKEN",
        "WHO",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    assert_eq!(keys, want, "{}", row.tail);
    assert!(row.tail.contains("KITH_STEP=svca"));
    assert!(row.tail.contains("WHO=agent-echo"));
    assert!(row.tail.contains("PATH=/usr/bin:/bin:/usr/sbin:/sbin"));
    assert!(
        row.tail.contains("TOKEN=[redacted]"),
        "the secret is redacted from the tail: {}",
        row.tail
    );
}

#[test]
fn no_secret_value_is_in_the_tail_the_file_or_the_status() {
    let lab = Lab::new("redact");
    lab.steps("svca: tools/noisy");
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Ok);
    assert!(row.tail.contains("token is [redacted]"), "{}", row.tail);
    let file = std::fs::read_to_string(lab.dir.join("state/steps/echo/svca.json")).unwrap();
    assert!(!file.contains(SECRET), "{file}");
    let status = status::report(&lab.state(), None, &|_| true).to_string();
    assert!(!status.contains(SECRET), "{status}");
    // the run record has no argv or env either
    std::fs::read_dir(lab.dir.join("state/steps"))
        .unwrap()
        .flatten()
        .for_each(|e| {
            if let Ok(t) = std::fs::read_to_string(e.path()) {
                assert!(!t.contains(SECRET));
            }
        });
    let audit = std::fs::read_to_string(lab.dir.join("secrets/auth.log")).unwrap();
    assert!(
        audit.contains("\tstep\tsvca\tp1\tfor=echo\t") && !audit.contains(SECRET),
        "{audit}"
    );
}

#[test]
fn not_granted_is_no_start_and_a_revoke_between_two_passes_stops_the_second() {
    let lab = Lab::new("grant");
    assert_eq!(lab.run(&lab.fast())[0].outcome, Outcome::Ok);
    std::fs::remove_file(lab.dir.join("agents/echo/ran")).unwrap();
    lab.tables(false);
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::NotGranted, "{row:?}");
    assert!(row.tail.contains("no grant for svca"), "{}", row.tail);
    assert!(!lab.ran(), "the program did not start");
    // the refusal is the step's last result
    let seen = status::report(&lab.state(), Some("echo"), &|_| false);
    assert_eq!(seen["steps"][0]["outcome"], "not-granted");
}

#[test]
fn a_failing_step_is_failed_with_its_exit_and_what_it_said() {
    let lab = Lab::new("fail");
    lab.steps("svca: tools/fail");
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!((row.outcome, row.exit), (Outcome::Failed, Some(7)));
    assert!(row.tail.contains("oops"));
}

#[test]
fn the_deadline_kills_the_whole_group_grandchildren_too() {
    let lab = Lab::new("deadline");
    lab.steps("svca: tools/sleeper");
    let opts = Opts {
        deadline: Duration::from_secs(4),
        grace: Duration::from_millis(300),
        min_gap: None,
    };
    let row = lab.run(&opts).remove(0);
    assert_eq!(row.outcome, Outcome::Timeout, "{row:?}");
    let gc: i64 = std::fs::read_to_string(lab.dir.join("agents/echo/gc.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wait_until("the grandchild to be gone", || {
        !os::pid_probe(gc) || zombie(gc)
    });
    // and the lock is free again
    assert!(run::take_lock(&lab.state(), "echo").unwrap().is_some());
    assert!(status::read_running(&lab.state(), "echo").is_none());
}

/// `ps` says a process is a zombie: dead, only not collected yet (its parent was the group's killed shell).
fn zombie(pid: i64) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().starts_with('Z')
}

#[test]
fn a_second_pass_while_one_runs_skips() {
    let lab = Lab::new("busy");
    // a pass holds the lock
    let held = run::take_lock(&lab.state(), "echo").unwrap().unwrap();
    let row = lab.pass(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Busy);
    assert!(!lab.ran());
    drop(held);
    assert_eq!(lab.run(&lab.fast())[0].outcome, Outcome::Ok);
}

/// Builds the job a step is started with, as `run_step` does, so a test can stop between the halves of the start.
fn job<'a>(lab: &'a Lab, snap: &'a Path, tool: &str, opts: &'a Opts) -> run::Job<'a> {
    let grant = secrets::step_grant(&lab.ctx.secrets, lab.ctx.env.clone(), "echo", "svca").unwrap();
    run::Job {
        ctx: &lab.ctx,
        agent: "echo",
        service: "svca",
        version: "v1",
        snap,
        argv: vec![snap.join("tools").join(tool).into_os_string()],
        env: run::child_env(&lab.ctx, "echo", "svca", &grant.own),
        secrets: grant.secrets,
        opts,
    }
}

#[test]
fn a_verb_killed_between_the_fork_and_the_go_byte_leaves_no_running_child() {
    let lab = Lab::new("forkdie");
    let opts = lab.fast();
    let snap = lab.dir.join("store/echo@v1");
    let lock = run::take_lock(&lab.state(), "echo").unwrap().unwrap();
    let started = run::spawn_parked(&job(&lab, &snap, "touch", &opts), &lock, false).unwrap();
    // recorded before the child may start
    let r =
        status::read_running(&lab.state(), "echo").expect("run.json is written before the go byte");
    assert_eq!(r.pgid, i64::from(started.parked.pid));
    wait_until("the child to lead its group", || os::pid_probe(-r.pgid));
    assert!(!lab.ran(), "and has not exec'd");
    // the verb dies: its descriptors close, the go pipe among them
    proc::close(started.parked.go);
    proc::close(started.parked.err);
    proc::close(started.capture_fd);
    wait_until("the parked child to exit", || {
        !os::pid_probe(-r.pgid) || procstart_gone(started.parked.pid)
    });
    std::thread::sleep(Duration::from_millis(100));
    assert!(!lab.ran(), "it exited without exec'ing");
    proc::reap(started.parked.pid, None, true);
    assert!(!os::pid_probe(-r.pgid), "no process of the group is left");
}

fn procstart_gone(pid: i32) -> bool {
    crate::procstart::probe(u32::try_from(pid).unwrap()) == crate::procstart::Probe::Gone
}

#[test]
fn a_verb_killed_mid_step_leaves_the_group_for_the_next_pass_to_kill_after_the_deadline() {
    let lab = Lab::new("middie");
    let opts = lab.fast();
    let snap = lab.dir.join("store/echo@v1");
    let lock = run::take_lock(&lab.state(), "echo").unwrap().unwrap();
    let started = run::spawn_parked(&job(&lab, &snap, "sleeper", &opts), &lock, false).unwrap();
    proc::write_byte(started.parked.go, b'1');
    proc::close(started.parked.go);
    let said = proc::read_to_end(started.parked.err);
    proc::close(started.parked.err);
    assert!(said.is_empty(), "the exec worked");
    let pgid = started.record.pgid;
    wait_until("the step to start its grandchild", || {
        lab.dir.join("agents/echo/gc.pid").exists()
    });
    // the verb dies: it closes everything it had, the lock among it. The group holds the lock.
    drop(lock);
    proc::close(started.capture_fd);
    // a pass before the deadline skips and leaves the group
    let row = lab.pass(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Busy);
    assert!(
        os::pid_probe(-pgid),
        "the group is not past its deadline: it stays"
    );
    // the deadline passes
    let mut r = status::read_running(&lab.state(), "echo").unwrap();
    r.deadline = status::now() - 1.0;
    status::write_running(&lab.state(), &r).unwrap();
    let row = lab.pass(&lab.fast()).remove(0);
    assert_eq!(
        row.outcome,
        Outcome::Busy,
        "this pass skips too, after killing"
    );
    wait_until("the group to be killed", || !group_has_live_member(pgid));
    // and the next pass runs
    proc::reap(started.parked.pid, None, true);
    wait_until("the lock to be free", || {
        run::take_lock(&lab.state(), "echo").unwrap().is_some()
    });
}

// a member of the group that is not a zombie; lists every process and filters on the group, since `ps -g` selects a
// process group on macOS but a session or group name on Linux
fn group_has_live_member(pgid: i64) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pgid=,stat="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).lines().any(|l| {
        let mut cols = l.split_whitespace();
        cols.next().and_then(|g| g.parse::<i64>().ok()) == Some(pgid)
            && cols.next().is_some_and(|s| !s.starts_with('Z'))
    })
}

#[test]
fn a_stale_record_from_a_verb_that_died_is_cleared_when_the_lock_is_free() {
    let lab = Lab::new("stale");
    let stale = status::Running {
        agent: "echo".into(),
        service: "svca".into(),
        pgid: 999_999,
        stamp: "e1".into(),
        started: 1.0,
        deadline: 2.0,
        version: "v1".into(),
    };
    status::write_running(&lab.state(), &stale).unwrap();
    assert!(
        !run::running_now(&stale),
        "a record from before this boot names nothing"
    );
    assert_eq!(lab.run(&lab.fast())[0].outcome, Outcome::Ok);
    assert!(status::read_running(&lab.state(), "echo").is_none());
}

#[test]
fn a_step_running_past_twice_its_time_limit_is_overdue_in_the_status() {
    let lab = Lab::new("overdue");
    let at = status::now();
    let mut r = status::Running {
        agent: "echo".into(),
        service: "svca".into(),
        pgid: 999_999,
        stamp: "e1".into(),
        started: at - 500.0,
        deadline: at - 200.0,
        version: "v1".into(),
    };
    status::write_running(&lab.state(), &r).unwrap();
    let seen = status::report(&lab.state(), None, &|_| true);
    assert_eq!(
        seen["running"][0]["overdue"], false,
        "past its deadline, not yet twice its limit"
    );
    r.started = at - 700.0;
    r.deadline = at - 400.0;
    status::write_running(&lab.state(), &r).unwrap();
    let seen = status::report(&lab.state(), None, &|_| true);
    assert_eq!(seen["running"][0]["overdue"], true);
}

#[test]
fn what_is_missing_is_a_row_not_a_start() {
    let lab = Lab::new("missing");
    // no pin and no good version
    std::fs::remove_file(lab.dir.join("store/.pointers/echo.pin")).unwrap();
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Failed);
    assert!(
        row.tail.contains("no pinned or good version"),
        "{}",
        row.tail
    );
    // the good version when there is no pin
    lab.write("store/.pointers/echo.good", "v1\n");
    assert_eq!(lab.run(&lab.fast())[0].outcome, Outcome::Ok);
    // a version that failed its checks never runs
    lab.write("store/echo@v1/.unchecked", "bad\n");
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(
        (row.outcome, row.tail.contains("not passed its checks")),
        (Outcome::Failed, true)
    );
    std::fs::remove_file(lab.dir.join("store/echo@v1/.unchecked")).unwrap();
    // an agent that is not installed
    let row = run::run_agent(&lab.ctx, "ghost", None, &lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Gone);
    // a step the package does not declare
    let row = run::run_agent(&lab.ctx, "echo", Some("nope"), &lab.fast()).remove(0);
    assert!(row.tail.contains("declares no step nope"), "{}", row.tail);
    // a declaration the runner would refuse (the snapshot may predate the check)
    let _ = std::fs::remove_file(lab.dir.join("agents/echo/ran"));
    lab.package("needs: [svca]\nsteps: {svca: skills/x.sh}\n");
    let row = lab.run(&lab.fast()).remove(0);
    assert_eq!(row.outcome, Outcome::Failed);
    assert!(!lab.ran());
}

#[test]
fn an_agent_with_no_steps_is_not_in_a_pass_and_a_recent_step_waits() {
    let lab = Lab::new("all");
    let gap = Opts {
        min_gap: Some(Duration::from_secs(60)),
        ..lab.fast()
    };
    let all = || {
        wait_until("the lock to be free", || {
            run::take_lock(&lab.state(), "echo").unwrap().is_some()
        });
        run::run_all(&lab.ctx, &gap)
    };
    let rows = all();
    assert_eq!(
        rows.iter().map(|r| r.outcome).collect::<Vec<_>>(),
        [Outcome::Ok]
    );
    // the timer's next pass, a moment later
    let rows = all();
    assert_eq!(
        rows.iter().map(|r| r.outcome).collect::<Vec<_>>(),
        [Outcome::Recent]
    );
    // a named step waits the same gap; with none it runs whatever its last start
    wait_until("the lock to be free", || {
        run::take_lock(&lab.state(), "echo").unwrap().is_some()
    });
    assert_eq!(
        run::step_now(&lab.ctx, "echo", "svca", &gap).outcome,
        Outcome::Recent
    );
    assert_eq!(
        run::step_now(&lab.ctx, "echo", "svca", &lab.fast()).outcome,
        Outcome::Ok
    );
    // nothing declared: no row at all
    lab.package("needs: [svca]\n");
    assert!(run::run_all(&lab.ctx, &gap).is_empty());
}

#[test]
fn the_verb_refuses_inside_a_run() {
    let lab = Lab::new("cli");
    for var in [
        "KITH_RUN_TOKEN",
        "CODEX_SANDBOX",
        "KITH_PERSON",
        "KITH_TURN_CLAIM",
    ] {
        let env = |k: &str| (k == var).then(|| "x".to_owned());
        let out = super::cli::run(&lab.ctx, &env, &["run".to_owned(), "--all".to_owned()]);
        assert_eq!(out.code, 1, "{var}");
        assert!(out.stderr.contains(var), "{}", out.stderr);
    }
    assert!(!lab.ran());
    // an empty variable is not a run
    let env = |k: &str| (k == "KITH_RUN_TOKEN").then(String::new);
    let out = super::cli::run(
        &lab.ctx,
        &env,
        &["run".to_owned(), "echo".to_owned(), "--json".to_owned()],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let rows: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(rows[0]["outcome"], "ok");
    // status reads, anywhere
    let any = |_: &str| Some("x".to_owned());
    let out = super::cli::run(&lab.ctx, &any, &["status".to_owned()]);
    assert_eq!(out.code, 0);
    let seen: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(seen["steps"][0]["agent"], "echo");
    assert_eq!(
        super::cli::run(&lab.ctx, &any, &["bogus".to_owned()]).code,
        2
    );
}

// ---- the broker (`steps serve`)

use super::serve::{self, Broker};

/// A lab whose package declares the step `touch` and a call on `svca` with the given program (declared with one literal argument).
fn broker_lab(name: &str, call_tool: &str) -> Lab {
    let lab = Lab::new(name);
    lab.package(&format!(
        "needs: [svca]\nsteps: {{svca: tools/touch}}\ncalls: {{svca: tools/{call_tool} --pinned}}\n"
    ));
    lab.tool(
        "echoargs",
        "#!/bin/sh\necho \"argc=$#\"\nfor a in \"$@\"; do echo \"arg=$a\"; done\n\
         echo \"token_set=${TOKEN:+yes}\"\necho \"pwd=$(pwd)\"\necho \"step=${KITH_STEP:-none} call=${KITH_CALL:-none}\"\n\
         echo \"env=$(/usr/bin/env | /usr/bin/cut -d= -f1 | /usr/bin/sort | /usr/bin/tr '\\n' ' ')\"\n",
    );
    lab.tool(
        "leak",
        "#!/bin/sh\necho \"the token is $TOKEN\"\necho \"$TOKEN\" >&2\n",
    );
    lab.tool("slow", "#!/bin/sh\nsleep 30 &\nwait\n");
    lab
}

fn ask(b: &mut Broker, name: &str, args: &Value) -> (bool, Value) {
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                     "params": {"name": name, "arguments": args}});
    let r = b.handle(&req).unwrap();
    let c = &r["result"];
    let body = c["content"][0]["text"].as_str().unwrap();
    let parsed = serde_json::from_str(body).unwrap_or_else(|_| Value::String(body.to_owned()));
    (c["isError"].as_bool().unwrap(), parsed)
}

fn say(b: &mut Broker, args: &[&str]) -> (bool, Value) {
    ask(b, "call_svca", &json!({"args": args}))
}

#[test]
fn the_broker_lists_a_tool_for_each_declared_step_and_call() {
    let lab = broker_lab("serve-list", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let init = b
        .handle(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}))
        .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert!(
        b.handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none()
    );
    let list = b
        .handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["step_svca", "call_svca"]);
    // the line protocol: one answer per request, none for a notification
    let mut out = Vec::new();
    let input = "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\nnot json\n";
    b.serve(input.as_bytes(), &mut out);
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!((lines.len(), lines[0]["id"].clone()), (2, json!(7)));
    assert_eq!(lines[1]["error"]["code"], -32700);
}

#[test]
fn a_call_gets_its_arguments_after_a_literal_dashes_and_a_fixed_world() {
    let lab = broker_lab("serve-args", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let (bad, got) = say(&mut b, &["--base-url=x", "a b"]);
    assert!(!bad, "{got}");
    let out = got["stdout"].as_str().unwrap();
    // the declared argument first, then `--`, then the run's own, whatever they look like
    let args: Vec<&str> = out.lines().filter(|l| l.starts_with("arg=")).collect();
    assert_eq!(
        args,
        ["arg=--pinned", "arg=--", "arg=--base-url=x", "arg=a b"]
    );
    assert!(out.contains("token_set=yes"), "{out}");
    // the working folder is the pinned snapshot; the environment is the fixed set and the service's own
    assert!(
        out.contains(&format!("pwd={}", path(&lab.dir.join("store/echo@v1")))),
        "{out}"
    );
    assert!(out.contains("step=none call=svca"), "{out}");
    let env = out.lines().find(|l| l.starts_with("env=")).unwrap();
    let names: Vec<&str> = env.trim_start_matches("env=").split(' ').collect();
    for must in [
        "HOME",
        "PATH",
        "TMPDIR",
        "KITH_AGENT",
        "KITH_HOME",
        "TOKEN",
        "WHO",
    ] {
        assert!(names.contains(&must), "{must} in {env}");
    }
    for never in ["KITH_PERSON", "KITH_RUN_TOKEN", "KITH_STATE", "KITH_AGENTS"] {
        assert!(!names.contains(&never), "{never} in {env}");
    }
}

#[test]
fn a_call_answers_with_every_secret_value_redacted() {
    let lab = broker_lab("serve-redact", "leak");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let (bad, got) = say(&mut b, &[]);
    assert!(!bad, "{got}");
    assert_eq!(got["stdout"], "the token is [redacted]\n");
    assert_eq!(got["stderr"], "[redacted]\n");
    assert!(!got.to_string().contains(SECRET));
}

#[test]
fn the_arguments_are_bounded_and_the_forty_first_call_is_refused() {
    let lab = broker_lab("serve-limits", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let nine = ["1"; 9];
    let (bad, why) = say(&mut b, &nine);
    assert!(bad && why.as_str().unwrap().contains("at most 8"), "{why}");
    let (bad, why) = say(&mut b, &[&"x".repeat(501)]);
    assert!(bad && why.as_str().unwrap().contains("500 bytes"), "{why}");
    let (bad, why) = say(&mut b, &["a\nb"]);
    assert!(bad && why.as_str().unwrap().contains("newline"), "{why}");
    let (bad, why) = ask(&mut b, "call_svca", &json!({"args": "x"}));
    assert!(
        bad && why.as_str().unwrap().contains("array of strings"),
        "{why}"
    );
    // four refusals above were calls too: thirty-six more are answered, the next is not
    for n in 5..=serve::MAX_CALLS {
        let (bad, got) = say(&mut b, &["ok"]);
        assert!(!bad, "call {n}: {got}");
    }
    let (bad, why) = say(&mut b, &["ok"]);
    assert!(bad && why.as_str().unwrap().contains("40 calls"), "{why}");
    // a second session starts at none
    let mut again = Broker::open(&lab.ctx, "echo").unwrap();
    assert!(!say(&mut again, &["ok"]).0);
}

#[test]
fn an_ungrant_between_two_calls_refuses_the_second() {
    let lab = broker_lab("serve-ungrant", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    assert!(!say(&mut b, &["one"]).0);
    lab.tables(false);
    let (bad, got) = say(&mut b, &["two"]);
    assert!(bad, "{got}");
    assert_eq!(got["outcome"], "not-granted");
    assert!(got.get("stdout").is_none());
    // and the step likewise
    let (bad, got) = ask(&mut b, "step_svca", &json!({}));
    assert!(bad && got["outcome"] == "not-granted", "{got}");
    assert!(!lab.ran());
    // granted again, it answers again
    lab.tables(true);
    assert!(!say(&mut b, &["three"]).0);
}

#[test]
fn a_call_that_runs_past_the_deadline_is_killed_with_what_it_started() {
    let lab = broker_lab("serve-slow", "slow");
    let mut b = Broker::open(&lab.ctx, "echo")
        .unwrap()
        .with_deadline(Duration::from_millis(300));
    let started = Instant::now();
    let (bad, got) = say(&mut b, &[]);
    assert!(bad && got["outcome"] == "timeout", "{got}");
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_step_asked_while_the_lock_is_held_answers_the_last_status() {
    let lab = broker_lab("serve-busy", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let (bad, ran) = ask(&mut b, "step_svca", &json!({}));
    assert!(!bad && ran["outcome"] == "ok", "{ran}");
    assert!(lab.ran());
    let _ = std::fs::remove_file(lab.dir.join("agents/echo/ran"));
    // the timer's pass holds the lock
    let mut held = None;
    wait_until("the lock to be free", || {
        held = run::take_lock(&lab.state(), "echo").unwrap();
        held.is_some()
    });
    let (bad, got) = ask(&mut b, "step_svca", &json!({}));
    assert!(!bad, "busy is an answer, not an error: {got}");
    assert_eq!(got["outcome"], "busy");
    assert_eq!(got["last"]["outcome"], "ok");
    assert!(!lab.ran(), "nothing ran while the lock was held");
    // a call takes the same lock: it is busy too, and runs once the lock is free
    let (bad, got) = say(&mut b, &["x"]);
    assert!(bad && got["outcome"] == "busy", "{got}");
    drop(held);
    assert!(!say(&mut b, &["x"]).0);
}

#[test]
fn a_run_that_loops_on_a_step_runs_it_once_a_gap_and_each_ask_is_a_call() {
    let lab = broker_lab("serve-loop", "echoargs");
    let mut b = Broker::open(&lab.ctx, "echo").unwrap();
    let (bad, ran) = ask(&mut b, "step_svca", &json!({}));
    assert!(!bad && ran["outcome"] == "ok", "{ran}");
    assert!(lab.ran());
    let _ = std::fs::remove_file(lab.dir.join("agents/echo/ran"));
    // the run asks again and again: no second push inside the gap, each answer says what the last one did
    for n in 2..=serve::MAX_CALLS {
        let (bad, got) = ask(&mut b, "step_svca", &json!({}));
        assert!(!bad, "recent is an answer, not an error: {got}");
        assert_eq!(got["outcome"], "recent", "ask {n}");
        assert_eq!(got["last"]["outcome"], "ok");
    }
    assert!(!lab.ran(), "the step ran once");
    // and every ask counted: the next tool call of either kind is refused
    let (bad, why) = ask(&mut b, "step_svca", &json!({}));
    assert!(bad && why.as_str().unwrap().contains("40 calls"), "{why}");
    let (bad, why) = say(&mut b, &["ok"]);
    assert!(bad && why.as_str().unwrap().contains("40 calls"), "{why}");
    // the gap is the step's own, not the session's: another session inside it answers recent too
    let mut again = Broker::open(&lab.ctx, "echo").unwrap();
    assert_eq!(
        ask(&mut again, "step_svca", &json!({})).1["outcome"],
        "recent"
    );
    // once the last start is older than the gap, the step runs again
    let mut r = status::last_row(&lab.state(), "echo", "svca").unwrap();
    r["started"] = json!(status::now() - serve::STEP_GAP.as_secs_f64() - 1.0);
    std::fs::write(
        status::agent_dir(&lab.state(), "echo").join("svca.json"),
        format!("{r}\n"),
    )
    .unwrap();
    let (bad, ran) = ask(&mut again, "step_svca", &json!({}));
    assert!(!bad && ran["outcome"] == "ok", "{ran}");
    assert!(lab.ran());
}

const BROKER_LAB: &str = "KITH_STEPS_TEST_BROKER_LAB";

/// Not a test of its own: with [`BROKER_LAB`] set, the broker of that lab making one call (it does nothing otherwise).
#[test]
fn broker_process_of_a_test() {
    let Some(dir) = std::env::var_os(BROKER_LAB) else {
        return;
    };
    let ctx = lab_ctx(Path::new(&dir));
    let mut b = Broker::open(&ctx, "echo").unwrap();
    let _ = say(&mut b, &[]);
}

#[test]
fn a_broker_killed_mid_call_leaves_a_recorded_group_the_next_pass_kills_after_its_deadline() {
    let lab = broker_lab("serve-die", "slow");
    // the broker serves in another process (this test binary, running `broker_process_of_a_test` alone); the test kills it
    // mid-call as a crashed codex would
    let mut broker = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "steps::tests::broker_process_of_a_test",
            "--test-threads=1",
        ])
        .env(BROKER_LAB, &lab.dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = i32::try_from(broker.id()).unwrap();
    let mut rec = None;
    wait_until("the call to be recorded and started", || {
        rec = status::read_running(&lab.state(), "echo").filter(|r| group_has_live_member(r.pgid));
        rec.is_some()
    });
    let rec = rec.unwrap();
    assert_eq!(rec.service, "svca");
    assert_ne!(rec.pgid, i64::from(pid), "the call leads its own group");
    broker.kill().unwrap();
    broker.wait().unwrap();
    // the broker is gone; its call is not, and it holds the lock
    assert!(os::pid_probe(-rec.pgid));
    assert_eq!(lab.pass(&lab.fast())[0].outcome, Outcome::Busy);
    assert!(os::pid_probe(-rec.pgid), "before its deadline it stays");
    // past its deadline, the next pass kills the whole group
    let mut r = status::read_running(&lab.state(), "echo").unwrap();
    r.deadline = status::now() - 1.0;
    status::write_running(&lab.state(), &r).unwrap();
    assert_eq!(lab.pass(&lab.fast())[0].outcome, Outcome::Busy);
    wait_until("the group to be killed", || {
        !group_has_live_member(rec.pgid)
    });
    wait_until("the lock to be free", || {
        run::take_lock(&lab.state(), "echo").unwrap().is_some()
    });
}

#[test]
fn a_package_whose_pin_is_missing_or_declares_nothing_has_no_broker() {
    let lab = broker_lab("serve-none", "echoargs");
    lab.package("needs: [svca]\n");
    assert!(
        Broker::open(&lab.ctx, "echo")
            .err()
            .unwrap()
            .contains("declares no steps")
    );
    std::fs::remove_file(lab.dir.join("store/.pointers/echo.pin")).unwrap();
    assert!(
        Broker::open(&lab.ctx, "echo")
            .err()
            .unwrap()
            .contains("no pinned or good version")
    );
    lab.package("needs: [svca]\ncalls: {svca: skills/x.sh}\n");
    assert!(Broker::open(&lab.ctx, "echo").is_err());
}

#[test]
fn the_launch_adds_the_broker_for_the_owners_own_codex_run_alone() {
    let lab = broker_lab("serve-wanted", "echoargs");
    let pkg = lab.dir.join("store/echo@v1");
    assert!(serve::wanted(true, false, false, &pkg));
    assert!(!serve::wanted(false, false, false, &pkg), "a guest's run");
    assert!(
        !serve::wanted(true, true, false, &pkg),
        "a helper's (nested) run"
    );
    assert!(!serve::wanted(true, false, true, &pkg), "a Claude run");
    lab.package("needs: [svca]\n");
    assert!(!serve::wanted(true, false, false, &pkg), "nothing declared");
    // the entry: this program, a fixed environment of locations, never a person or a run
    let launch = |k: &str| match k {
        "HOME" => Some("/h".to_owned()),
        "KITH_STATE" => Some("/s".to_owned()),
        "KITH_PERSON" | "KITH_RUN_TOKEN" | "NOTION_API_KEY" => Some("leak".to_owned()),
        _ => None,
    };
    let e = serve::mcp_entry("/p/kith", "echo", &launch);
    assert_eq!(e["command"], "/p/kith");
    assert_eq!(
        e["args"],
        json!(["kernel", "steps", "serve", "--agent", "echo"])
    );
    assert_eq!(e["env"], json!({"HOME": "/h", "KITH_STATE": "/s"}));
}

#[test]
fn calls_are_declared_like_steps_and_checked_like_them() {
    let d = declared("needs: [a]\nsteps: {a: tools/s}\ncalls: {a: tools/c --x, b: tools/d}\n");
    assert_eq!(d.errors, Vec::<String>::new());
    assert_eq!(
        (d.steps.len(), d.calls.len(), d.calls[0].args.clone()),
        (1, 2, vec!["--x".to_owned()])
    );
    assert!(
        declared("calls: {a: skills/x.py}")
            .errors
            .join("|")
            .contains("calls: a: the program")
    );
    assert!(
        declared("calls: {a: tools/x, a: tools/y}").errors[0]
            .contains("calls: a is declared twice")
    );
    assert!(declared("calls:\n  a: tools/x\n").errors[0].contains("write calls as a one-line map"));
    let dir = std::env::temp_dir().join(format!("kith-calls-pkg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools/ok.sh"), "#!/bin/sh\n").unwrap();
    std::fs::write(
        dir.join("capabilities.yaml"),
        "calls: {a: tools/ok.sh, b: tools/missing.sh}\n",
    )
    .unwrap();
    let got = problems(&dir, &["a".to_owned()]).join("|");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(got.contains("calls: b is not in needs:"), "{got}");
    assert!(
        got.contains("calls: tools/missing.sh is not a file under tools/"),
        "{got}"
    );
    assert!(!got.contains("calls: a "), "{got}");
}

#[test]
fn the_serve_verb_refuses_inside_a_run_and_without_an_agent() {
    let lab = broker_lab("serve-cli", "echoargs");
    let env = |k: &str| (k == "KITH_RUN_TOKEN").then(|| "x".to_owned());
    let serve_echo = ["serve", "--agent", "echo"].map(str::to_owned);
    let out = super::cli::run(&lab.ctx, &env, &serve_echo);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("KITH_RUN_TOKEN"), "{}", out.stderr);
    let none = |_: &str| None;
    assert_eq!(
        super::cli::run(&lab.ctx, &none, &["serve".to_owned()]).code,
        2
    );
}
