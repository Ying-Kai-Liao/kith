#![allow(clippy::unwrap_used)]
#![cfg(unix)]
//! `kith kernel steps` as a process: a role's declared step run from its pinned snapshot with the granted service's secret, the
//! refusal inside a run, and a verb killed in the middle of a step (the group and the lock stay; the next pass kills the group
//! once it is past its deadline). The program, the grant, the secrets and the lock are the real ones; only the package, its
//! snapshot and the tables are built here, in a throwaway home with a cleared environment.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const KITH: &str = env!("CARGO_BIN_EXE_kith");
const SECRET: &str = "not-a-secret-cli";

struct Lab {
    dir: PathBuf,
}

impl Lab {
    fn new(name: &str) -> Lab {
        let dir = std::env::temp_dir().join(format!("kith-steps-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lab = Lab { dir: std::fs::canonicalize(&dir).unwrap() };
        lab.write(
            "kernel/services/svca.json",
            &json!({"kind": "mcp", "secrets": ["TOKEN"], "mcp": {"command": "x", "env": {"WHO": "agent-$KITH_AGENT"}}})
                .to_string(),
        );
        lab.write("mstate/secrets/token.env", &format!("TOKEN={SECRET}\n"));
        lab.grant(true);
        lab.write("agents/echo/role/agent.md", "---\nname: echo\n---\n");
        lab.write("agents/echo/data/.keep", "");
        lab.write("home/.keep", "");
        lab.package("needs: [svca]\nsteps: {svca: tools/envout}\n");
        lab.tool("envout", "#!/bin/sh\n/usr/bin/env > \"$KITH_HOME/env.out\"\necho done\n");
        lab.tool("touch", "#!/bin/sh\necho ran > \"$KITH_HOME/ran\"\n");
        lab.tool("sleeper", "#!/bin/sh\necho started > \"$KITH_HOME/started\"\nexec /bin/sleep 300\n");
        lab
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let f = self.dir.join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, text).unwrap();
        f
    }

    fn grant(&self, on: bool) {
        let token = self.dir.join("mstate/secrets/token.env");
        let tables = json!({
            "profiles": {"p1": {"TOKEN": format!("env-file:{}#TOKEN", token.display())}},
            "grants": if on { json!({"echo": {"svca": "p1"}}) } else { json!({}) },
            "env": {}, "presets": {}, "members": {}, "invites": {}, "retired": {}, "once": {},
            "people": {"kai": {"owner": true, "name": "Kai"}},
        });
        self.write("mstate/secrets/auth.json", &tables.to_string());
    }

    /// The pinned snapshot (and the working copy it was made from).
    fn package(&self, caps: &str) {
        self.write("mstate/store/echo@v1/capabilities.yaml", caps);
        self.write("mstate/store/echo@v1/agent.md", "---\nname: echo\n---\n");
        self.write("agents/echo/role/capabilities.yaml", caps);
        self.write("mstate/store/.pointers/echo.pin", "v1\n");
    }

    fn tool(&self, name: &str, body: &str) {
        for rel in [format!("mstate/store/echo@v1/tools/{name}"), format!("agents/echo/role/tools/{name}")] {
            let f = self.write(&rel, body);
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(KITH);
        c.env_clear()
            .env("HOME", self.dir.join("home"))
            .env("PATH", "/usr/bin:/bin")
            .env("KITH_STATE", self.dir.join("mstate"))
            .env("KITH_AGENTS", self.dir.join("agents"))
            .args(["kernel", "steps", "--kernel"])
            .arg(self.dir.join("kernel"))
            .args(args);
        c
    }

    fn rows(&self, args: &[&str]) -> Vec<Value> {
        let out = self.command(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<Value>(&out.stdout).unwrap().as_array().unwrap().clone()
    }

    fn running_file(&self) -> PathBuf {
        self.dir.join("mstate/steps/echo/run.json")
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if let Some(pgid) = std::fs::read_to_string(self.running_file())
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["pgid"].as_i64())
        {
            let _ = Command::new("/bin/kill").args(["-9", &format!("-{pgid}")]).status();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Members of a process group that are not zombies.
fn group_members(pgid: i64) -> usize {
    // `ps -g` means the session on macOS but a group *name* on Linux (procps), so list everything and filter on the pgid column
    let out = Command::new("/bin/ps").args(["-A", "-o", "pgid=,stat="]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().split_once(char::is_whitespace))
        .filter(|(g, stat)| g.trim() == pgid.to_string() && !stat.trim().is_empty() && !stat.trim().starts_with('Z'))
        .count()
}

#[test]
fn a_declared_step_runs_with_the_fixed_env_and_the_service_s_secret() {
    let lab = Lab::new("ok");
    let rows = lab.rows(&["run", "--all", "--json"]);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["outcome"], "ok", "{rows:?}");
    assert_eq!(rows[0]["agent"], "echo");
    assert!(!rows[0].to_string().contains(SECRET));
    // what the program really saw: the fixed set plus TOKEN and WHO, nothing of the verb's environment
    let seen = std::fs::read_to_string(lab.dir.join("agents/echo/env.out")).unwrap();
    let keys: std::collections::BTreeSet<&str> = seen
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, _)| k))
        .filter(|k| !["PWD", "SHLVL", "_", "OLDPWD", "__CF_USER_TEXT_ENCODING"].contains(k))
        .collect();
    let want: std::collections::BTreeSet<&str> = [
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
    .into();
    assert_eq!(keys, want, "{seen}");
    assert!(seen.contains(&format!("TOKEN={SECRET}")));
    // the status, as the host and the broker read it: JSON, with no secret in it
    let out = lab.command(&["status"]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains(SECRET), "{text}");
    let status: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(status["steps"][0]["outcome"], "ok");
    assert_eq!(status["running"], json!([]));
    // a timer pass right after this one waits
    let rows = lab.rows(&["run", "--all", "--json"]);
    assert_eq!(rows[0]["outcome"], "recent");
}

#[test]
fn the_verb_refuses_inside_a_run_and_does_not_start_anything() {
    let lab = Lab::new("refuse");
    lab.package("needs: [svca]\nsteps: {svca: tools/touch}\n");
    for var in ["KITH_RUN_TOKEN", "CODEX_SANDBOX"] {
        let out = lab.command(&["run", "echo"]).env(var, "1").output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{var}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(var));
    }
    assert!(!lab.dir.join("agents/echo/ran").exists());
}

#[test]
fn a_step_that_is_not_granted_does_not_start() {
    let lab = Lab::new("grant");
    lab.package("needs: [svca]\nsteps: {svca: tools/touch}\n");
    lab.grant(false);
    let rows = lab.rows(&["run", "echo", "--json"]);
    assert_eq!(rows[0]["outcome"], "not-granted", "{rows:?}");
    assert!(!lab.dir.join("agents/echo/ran").exists());
}

#[test]
fn a_verb_killed_mid_step_leaves_the_group_and_the_next_pass_kills_it_after_the_deadline() {
    let lab = Lab::new("killed");
    lab.package("needs: [svca]\nsteps: {svca: tools/sleeper}\n");
    let mut verb = lab.command(&["run", "echo", "--json"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    wait_until("the step to start", || lab.dir.join("agents/echo/started").exists());
    let run: Value = serde_json::from_str(&std::fs::read_to_string(lab.running_file()).unwrap()).unwrap();
    let pgid = run["pgid"].as_i64().unwrap();
    verb.kill().unwrap();
    let _ = verb.wait();
    assert_eq!(group_members(pgid), 1, "the step outlives its verb, in a group of its own");

    // the lock stays with the group: another pass skips, and the group is not yet past its deadline
    let rows = lab.rows(&["run", "echo", "--json"]);
    assert_eq!(rows[0]["outcome"], "busy", "{rows:?}");
    assert_eq!(group_members(pgid), 1);

    // the deadline passes
    let mut run = run;
    run["deadline"] = json!(1.0);
    std::fs::write(lab.running_file(), run.to_string()).unwrap();
    let rows = lab.rows(&["run", "echo", "--json"]);
    assert_eq!(rows[0]["outcome"], "busy", "{rows:?}");
    wait_until("the group to be killed", || group_members(pgid) == 0);

    // and the pass after that runs the step again
    lab.package("needs: [svca]\nsteps: {svca: tools/touch}\n");
    wait_until("the lock to be free", || lab.rows(&["run", "echo", "--json"])[0]["outcome"] == "ok");
    assert!(lab.dir.join("agents/echo/ran").exists());
}

#[test]
fn what_the_verb_does_not_know_is_a_usage_error() {
    let lab = Lab::new("usage");
    let out = lab.command(&["bogus"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
