//! The origin of an owner's terminal run, asked of the host (`kernel/lib/kith_runenv.py AGENT --outbox`): the call key and the
//! outbox of the agent's app chat with the owner. The host answers `runEnv` over HTTP on its local endpoint (`hostlocal`: a socket only this
//! account can open, never loopback TCP) with its bearer token; a run with no host (`hostlocal::which`), or a host that is down,
//! older or says no, is no origin, and the run goes on without one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::assemble::Env;
use crate::hostlocal::{
    self,
    which::{self, Find},
};

/// The names a terminal run takes from the host's answer.
const NAMES: [&str; 3] = ["KITH_CALL_CHAT", "KITH_CALL_KEY", "KITH_RUN_OUTBOX"];

/// Python's `urlopen(timeout=4)`.
const TIMEOUT: Duration = Duration::from_secs(4);

/// The data folder of this run's host ([`hostlocal::which`]), or `None` when it has none.
fn host_data(kernel: &Path, env: &Env) -> Option<PathBuf> {
    let home = env.get("HOME").cloned().unwrap_or_default();
    match which::find(Path::new(&home), kernel, &|k: &str| env.get(k).cloned()) {
        Find::Host { data, .. } => Some(data),
        Find::NotMine => None,
    }
}

/// One `POST /api/runEnv` with a JSON body, over the host's local endpoint; the response's body when the status is 200.
fn post(data: &Path, token: &str, body: &str) -> Option<String> {
    let reply = hostlocal::post(data, "/api/runEnv", token, body, TIMEOUT).ok()?;
    (reply.status == 200).then(|| String::from_utf8(reply.body).ok())?
}

/// The host's `runEnv` answer for the owner's run of `agent` with the run outbox, or `None` when it can't be reached or doesn't
/// answer.
pub fn fetch(agent: &str, kernel: &Path, env: &Env) -> Option<Value> {
    let data = host_data(kernel, env)?;
    let token = std::fs::read_to_string(data.join("token")).ok()?;
    let body = json!({"agent": agent, "person": Value::Null, "outbox": true}).to_string();
    let out: Value = serde_json::from_str(&post(&data, token.trim(), &body)?).ok()?;
    out.get("env")?.is_object().then_some(out)
}

/// The variables an owner's terminal run takes from the host's answer, in the host's order; none when there is no answer.
pub fn outbox_env(agent: &str, kernel: &Path, env: &Env) -> Vec<(String, String)> {
    let Some(Value::Object(e)) = fetch(agent, kernel, env).and_then(|a| a.get("env").cloned())
    else {
        return vec![];
    };
    e.into_iter()
        .filter(|(k, _)| NAMES.contains(&k.as_str()))
        .filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_owned())))
        .collect()
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hostlocal::testkit;
    use std::io::Read as _;
    use std::net::TcpListener;

    fn rig(tag: &str, port: u16) -> (Env, PathBuf) {
        let dir = testkit::data_dir(&format!("renv-{tag}"));
        let env = [
            ("KITH_SERVE_DIR", dir.to_string_lossy().into_owned()),
            ("KITH_SERVE_PORT", port.to_string()),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into();
        (env, dir)
    }

    #[test]
    fn the_host_answers_with_the_outbox_names_only() {
        let (env, dir) = rig("ok", 1);
        let h = testkit::serve_once(
            &dir,
            "200 OK",
            r#"{"chat":"c","env":{"KITH_CALL_CHAT":"c","KITH_CALL_KEY":"k","KITH_RUN_OUTBOX":"/o","KITH_X":"no"}}"#,
        );
        let got = outbox_env("sam", Path::new("/nowhere"), &env);
        let sent = h.join().unwrap();
        assert!(sent.starts_with("POST /api/runEnv HTTP/1.1"));
        assert!(sent.contains("Authorization: Bearer tok"));
        assert!(sent.ends_with(r#"{"agent":"sam","person":null,"outbox":true}"#));
        assert_eq!(
            got,
            [
                ("KITH_CALL_CHAT", "c"),
                ("KITH_CALL_KEY", "k"),
                ("KITH_RUN_OUTBOX", "/o")
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
    }

    #[test]
    fn a_refusal_or_a_host_that_is_down_is_no_origin() {
        let (env, dir) = rig("no", 1);
        let h = testkit::serve_once(&dir, "403 Forbidden", r#"{"error":"no"}"#);
        assert!(
            outbox_env("sam", Path::new("/nowhere"), &env).is_empty(),
            "no origin"
        );
        h.join().unwrap();
        // Nothing listens here any more.
        assert!(
            outbox_env("sam", Path::new("/nowhere"), &env).is_empty(),
            "no origin"
        );
    }

    /// A squatter on the old port gets nothing: the host's owner token is never sent over TCP.
    #[test]
    fn a_squatter_on_the_port_receives_no_token() {
        let squatter = TcpListener::bind("127.0.0.1:0").unwrap();
        let (env, _) = rig("squat", squatter.local_addr().unwrap().port());
        squatter.set_nonblocking(true).unwrap();
        assert_eq!(
            outbox_env("sam", Path::new("/nowhere"), &env),
            Vec::<(String, String)>::new()
        );
        match squatter.accept() {
            Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock),
            Ok((mut c, _)) => {
                let mut got = String::new();
                c.set_nonblocking(true).unwrap();
                let _ = c.read_to_string(&mut got);
                panic!("the squatter was connected to; it read {got:?}");
            }
        }
    }

    /// Another home's run never reaches the host under `$HOME/.kith/serve`, which a run of the default folders would find.
    #[test]
    fn a_run_from_another_home_does_not_reach_the_host_under_home() {
        let home = testkit::data_dir("renv-other");
        let data = home.join(".kith").join("serve");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("token"), "tok\n").unwrap();
        let host = testkit::listen(&data);
        host.set_nonblocking(true).unwrap();
        let env: Env = [
            ("HOME", home.to_string_lossy().into_owned()),
            (
                "KITH_HOME",
                home.join("scratch").to_string_lossy().into_owned(),
            ),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into();
        assert_eq!(
            outbox_env("sam", Path::new("/nowhere"), &env),
            Vec::<(String, String)>::new()
        );
        assert!(host.accept().is_err(), "the host was connected to");
        let _ = std::fs::remove_dir_all(home);
    }
}
