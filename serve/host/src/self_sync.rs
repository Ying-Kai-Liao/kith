//! The sync tick for agent packages shared across Macs: every [`EVERY`] the host runs `kith kernel self sync --all --json`
//! (core/kernel `pkg::selfedit::sync`) as a child, one run at a time, killed at [`DEADLINE`]. The child does the work
//! under each role's own lock; the host never reads an agent folder itself. A role that is busy, not shared or already
//! the same as origin says so and is not logged; anything else (pushed, held, a sync card, a refused push) is.
//!
//! Off unless the kv key [`KEY`] is `on`: a role paused on a sync card has no owner item yet (a later package raises one
//! from these rows), and until then nothing should move roles between Macs unseen. `kith self sync` by hand and the
//! doctor line do not depend on it.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use crate::hub::Hub;

/// The host setting that turns the tick on (`on`, `true` or `1`); read at every pass, so no restart is needed.
pub const KEY: &str = "self_sync.tick";

const FIRST: Duration = Duration::from_secs(120);
const EVERY: Duration = Duration::from_secs(600);
/// A pass that is still running by then is killed; each network git in it has its own shorter limit.
const DEADLINE: Duration = Duration::from_secs(300);

/// Outcomes a pass leaves out of the log: nothing happened, or the role is not one the tick syncs.
const QUIET: &[&str] = &["same", "notShared", "busy"];

fn enabled(hub: &Hub) -> bool {
    matches!(hub.store.kv_get(KEY).as_deref().map(str::trim), Some("on" | "true" | "1"))
}

pub async fn run(hub: Arc<Hub>) {
    tokio::time::sleep(FIRST).await;
    loop {
        if enabled(&hub) {
            pass().await;
        }
        tokio::time::sleep(EVERY).await;
    }
}

async fn pass() {
    let Some(program) = crate::kernel::launch_program() else {
        tracing::debug!("self sync: no kith program to run");
        return;
    };
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(["kernel", "self", "sync", "--all", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(DEADLINE, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "self sync didn't start");
            return;
        }
        Err(_) => {
            tracing::warn!("self sync ran past its deadline and was stopped");
            return;
        }
    };
    let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let Some(rows) = said["agents"].as_array() else {
        tracing::warn!(why = %String::from_utf8_lossy(&out.stderr).trim(), "self sync gave no answer");
        return;
    };
    for row in rows.iter().filter(|r| !QUIET.contains(&r["outcome"].as_str().unwrap_or(""))) {
        let (agent, text) = (row["agent"].as_str().unwrap_or("?"), row["text"].as_str().unwrap_or(""));
        if row["card"].is_object() {
            // the role's edits are stuck on this Mac: `kith doctor` lists it until the owner merges
            tracing::warn!(agent = %agent, text = %text, "self sync: a sync card is open");
        } else {
            tracing::info!(agent = %agent, text = %text, "self sync");
        }
    }
}
