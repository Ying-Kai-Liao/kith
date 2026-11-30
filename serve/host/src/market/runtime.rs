//! What a local connector needs from this computer, and what it said when it failed:
//! a cheap runtime check before anything starts, and the tail of the child's stderr.

use anyhow::{Result, bail};
use std::{
    future::Future,
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt};

const TAIL_BYTES: usize = 4096;
const TAIL_LINES: usize = 20;
/// Secrets shorter than this would mangle ordinary words when blanked out.
const MIN_SECRET: usize = 4;

/// The connector's command is a runtime that is installed, and for Docker, running.
pub async fn preflight(command: &str) -> Result<()> {
    let daemon = || async {
        let mut docker = tokio::process::Command::new(crate::shell::program("docker"));
        docker.args(["version", "--format", "{{.Server.Version}}"]);
        let run = docker.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).status();
        matches!(tokio::time::timeout(Duration::from_secs(10), run).await, Ok(Ok(s)) if s.success())
    };
    check(command, |bin| crate::agent::backends::which(bin).is_some() || Path::new(bin).is_file(), daemon).await
}

/// `preflight` with its probes handed in, so tests need no Docker.
async fn check<F: Future<Output = bool>>(
    command: &str,
    found: impl Fn(&str) -> bool,
    daemon_running: impl FnOnce() -> F,
) -> Result<()> {
    let name = Path::new(command).file_stem().and_then(|s| s.to_str()).unwrap_or(command).to_ascii_lowercase();
    if !found(command) {
        bail!("{}", missing(&name, command));
    }
    if name == "docker" && !daemon_running().await {
        bail!("Docker is installed but not running. Start Docker Desktop (or `colima start`) and try again.");
    }
    Ok(())
}

fn missing(name: &str, command: &str) -> String {
    match name {
        "docker" => "Docker isn't installed on this computer. Install Docker Desktop and try again.".into(),
        "npx" | "npm" | "node" => {
            "npx (Node.js) isn't installed on this computer. Install Node.js and try again.".into()
        }
        "uvx" | "uv" => "uvx (uv) isn't installed on this computer. Install uv and try again.".into(),
        "dnx" | "dotnet" => "dnx (.NET) isn't installed on this computer. Install the .NET SDK and try again.".into(),
        _ => format!("{command} isn't installed on this computer. Install it and try again."),
    }
}

/// A connector saved by an older version can still hold a `{name}` the user never filled in.
pub fn stale_arguments(args: &[String]) -> Result<()> {
    if args.iter().any(|a| super::template::has_unfilled(a)) {
        bail!("This connector was installed by an older version. Remove it and add it again.");
    }
    Ok(())
}

/// The last few lines of a child's stderr, kept while it runs.
#[derive(Clone, Default)]
pub struct Tail(Arc<Mutex<Vec<u8>>>);

impl Tail {
    /// Keeps reading `stderr` until it closes. Await the handle to know the child is done talking.
    pub fn collect(&self, mut stderr: impl AsyncRead + Unpin + Send + 'static) -> tokio::task::JoinHandle<()> {
        let tail = self.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                tail.push(&buf[..n]);
            }
        })
    }

    fn push(&self, bytes: &[u8]) {
        let mut kept = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.extend_from_slice(bytes);
        let extra = kept.len().saturating_sub(TAIL_BYTES);
        kept.drain(..extra);
    }

    /// The last lines, trimmed, with every secret blanked out.
    pub fn text(&self, secrets: &[String]) -> String {
        let kept =
            String::from_utf8_lossy(&self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).into_owned();
        let lines: Vec<&str> = kept.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let from = lines.len().saturating_sub(TAIL_LINES);
        redact(&lines[from..].join("\n"), secrets)
    }
}

/// `text` with each secret replaced by `***`, longest first so a secret holding another goes whole.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut secrets: Vec<&String> = secrets.iter().filter(|s| s.len() >= MIN_SECRET).collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    secrets.into_iter().fold(text.to_owned(), |t, s| t.replace(s.as_str(), "***"))
}

/// Every value a connector was given that must not appear in an error: its env values and
/// the value of each `-e NAME=value` / `--env NAME=value` argument.
pub fn secret_values<'a>(env: impl IntoIterator<Item = &'a String>, args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = env.into_iter().cloned().collect();
    for (i, a) in args.iter().enumerate() {
        let flagged = i > 0 && matches!(args[i - 1].as_str(), "-e" | "--env");
        let inline = a.strip_prefix("--env=").or_else(|| a.strip_prefix("-e="));
        if let Some(v) = inline.or(flagged.then_some(a.as_str())).and_then(|a| a.split_once('=')) {
            out.push(v.1.to_owned());
        }
        // A secret input filled into `--api-key VALUE` or `--api-key=VALUE`: the stored connector keeps no
        // per-input secret mark, so the flag's name is what says the value is one.
        if let Some((_, v)) = a.split_once('=').filter(|(f, _)| f.starts_with('-') && credential_flag(f)) {
            out.push(v.to_owned());
        } else if i > 0 && args[i - 1].starts_with('-') && !args[i - 1].contains('=') && credential_flag(&args[i - 1]) {
            out.push(a.clone());
        }
    }
    out
}

fn credential_flag(flag: &str) -> bool {
    let flag = flag.to_ascii_lowercase();
    ["key", "token", "secret", "password", "passwd", "auth", "credential"].iter().any(|w| flag.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn names_the_missing_runtime_and_the_stopped_daemon() {
        let none = |_: &str| false;
        let up = || async { true };
        let down = || async { false };
        let err = |r: Result<()>| r.unwrap_err().to_string();
        assert!(err(check("docker", none, up).await).starts_with("Docker isn't installed"));
        assert!(err(check("npx", none, up).await).starts_with("npx (Node.js) isn't installed"));
        assert!(err(check("uvx", none, up).await).starts_with("uvx (uv) isn't installed"));
        assert!(err(check("dnx", none, up).await).starts_with("dnx (.NET) isn't installed"));
        assert!(err(check("/opt/x/server", none, up).await).contains("isn't installed"));
        let there = |_: &str| true;
        assert!(err(check("docker", there, down).await).starts_with("Docker is installed but not running"));
        assert!(check("docker", there, up).await.is_ok());
        // Only Docker has a daemon to ask.
        assert!(check("npx", there, down).await.is_ok());
    }

    #[test]
    fn a_secret_given_as_a_flag_value_is_masked_whichever_way_it_is_written() {
        let args: Vec<String> =
            ["--api-key", "SECRETVALUE", "--token=OTHERSECRET", "--port", "8085"].map(String::from).to_vec();
        let secrets = secret_values(&[], &args);
        let echoed = "bad args: --api-key SECRETVALUE --token=OTHERSECRET --port 8085";
        let shown = redact(echoed, &secrets);
        assert!(!shown.contains("SECRETVALUE") && !shown.contains("OTHERSECRET"), "{shown}");
        assert!(shown.contains("8085"));
    }

    #[test]
    fn stderr_keeps_a_bounded_tail_without_secrets() {
        let tail = Tail::default();
        for i in 0..100 {
            tail.push(format!("line {i} with hunter2-token\n").as_bytes());
        }
        let text = tail.text(&["hunter2-token".to_owned(), "ab".to_owned()]);
        assert!(!text.contains("hunter2"), "{text}");
        assert!(text.ends_with("line 99 with ***"));
        assert!(text.lines().count() <= TAIL_LINES);
        assert!(tail.0.lock().unwrap().len() <= TAIL_BYTES);
    }

    #[test]
    fn secrets_come_from_env_values_and_env_flags() {
        let args: Vec<String> = ["run", "-e", "TOKEN=abcd1234", "--env=K=v", "-e", "PLAIN"].map(String::from).to_vec();
        let env = ["envsecret".to_owned()];
        assert_eq!(secret_values(&env, &args), ["envsecret", "abcd1234", "v"]);
    }

    #[test]
    fn old_installs_with_unfilled_placeholders_are_refused() {
        let old = ["run".to_owned(), "GITHUB_PERSONAL_ACCESS_TOKEN={token}".to_owned()];
        assert!(stale_arguments(&old).unwrap_err().to_string().contains("older version"));
        assert!(stale_arguments(&["-y".to_owned(), "pkg@1.0.0".to_owned()]).is_ok());
    }
}
