//! Chat channels: Discord, Telegram and Slack bots for kith, inside the host. Each platform plugs in as an
//! [`Adapter`]; a bot runs here when its profile is granted to the client `serve` in kith-auth.
//!
//! What it does for a message, whatever the platform: finds the person (`hq-auth who`, `/link CODE` to link an
//! account), picks the agent (`@agent`, the thread's last agent, the room's default, or asks "who should take
//! this?"), keeps a thread per task with a session per agent, queues messages sent while the agent works (merging
//! them, and with Jev stopping, restarting or splitting the work), and runs each turn as a subprocess
//! `hq <agent> <task>` under the resource gate. Agents' own posts (`hq-send`) reach the thread through the run's
//! outbox folder (`HQ_BRIDGE_OUTBOX`).
//!
//! The router needs the Jev key: `kith-auth grant serve jev-browser <profile>`, or every message sent while an
//! agent works is merged.
//!
//! State: `<data dir>/channels/state.json` (the bridge's v2 schema), run outboxes and attachments next to it. The
//! first time a connection starts here its entries are copied from the retired Python bridge's
//! `~/.kith/bridge/state.json` when a Mac still has one, which is only read.
//!
//! A host whose `KITH_SERVE_HOME` is not the default data folder runs no channels (hq-auth and `~/.hq` are global, so a
//! test host would take over the real bots): it asks neither hq-auth nor reads the bridge's state. `KITH_SERVE_CHANNELS=1`
//! opts a non-default home in; `/health` shows `channels.off` with the reason.
//!
//! Settings: the `channels` object in `<data dir>/config.json`, read at start:
//! `enabled` (default true), `dm_default` (the agent the owner's new DMs go to, default `personal`),
//! `debounce_s` (seconds to wait for more messages before a run starts, default 2), `router` (`jev` or `off`,
//! default `jev` when a Jev key is found), `interrupt` (false: corrections wait for the next turn instead of
//! restarting the run, default true), `context_show` (a reply ends with a "context N%" line once the session is at
//! least this full, default 30, `"off"` never; the apps get it as `contextPercent` on a turn's last agent entry), `permission_mode` (the owner's runs; unset leaves it to the agent's
//! settings and hq's default), `discord_guild` (server name or id for the Discord adapter; only its owner counts as
//! hq's owner before linking).
//!
//! Connections: for each of discord, telegram and slack, the profiles `hq-auth granted --for serve <platform>`
//! lists; their secrets come from `hq-auth get --for serve --profile <p> <platform> <VAR>` and are never logged.

#![allow(dead_code)] // the adapters (next packages) use what is not called yet

mod adapter;
mod attachments;
mod core;
mod discord;
pub(crate) mod hq;
mod judge;
mod manager;
mod queue;
pub(crate) mod run;
pub(crate) mod settings;
mod slack;
mod state;
mod telegram;
pub(crate) mod text;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use adapter::{Adapter, Alive, Constructor, Ended, Fut, Incoming, Reaction, Secrets, StopPress};
pub use core::Core;
#[allow(unused_imports)]
pub use manager::Registry;
pub use manager::status;
pub use queue::Wake;

use crate::hub::Hub;
use std::path::Path;
use std::sync::Arc;

/// The running core, for the host to reach the chat runs of a person whose access ended.
static CORE: std::sync::OnceLock<Arc<Core>> = std::sync::OnceLock::new();

/// Ends the chat-channel runs of `person` (all, or only those on agents they may no longer use). A host without
/// channels has none.
pub async fn stop_person_runs(person: &str, only_denied: bool) {
    if let Some(core) = CORE.get() {
        let n = core.stop_person(person, only_denied).await;
        if n > 0 {
            tracing::info!(person, n, "stopped channel runs after an access change");
        }
    }
}

/// An approved card's resume for a channel thread (`wk` is `<thread>#<agent>`). A host without channels reports
/// `Offline`: the resume stays owed.
pub fn wake(wk: &str, text: &str, claim: impl FnOnce() -> Vec<String>) -> Wake {
    CORE.get().map_or(Wake::Offline, |core| core.wake(wk, text, claim))
}

/// [`wake`] for a wake turn the core queued and the host claimed (`WK4c`): the note is a batch of its own, kept in memory only.
pub fn wake_claimed(wk: &str, text: &str, claimed: Arc<crate::cards::resume::ChannelWake>) -> Wake {
    CORE.get().map_or(Wake::Offline, |core| core.wake_claimed(wk, text, claimed))
}

/// A claimed wake whose claim was given back: its note leaves the thread's inbox and its claim record (`WK4c`), so nothing of the
/// host's can send it again while the core's turn is queued for the next pull.
pub fn forget_wake(w: &crate::cards::resume::ChannelWake) {
    if let Some(core) = CORE.get() {
        core.forget_wake(w);
    }
}

/// The session the thread last ran `wk`'s agent on (the primary account's), for the writer check before a wake is claimed.
pub fn session_of(wk: &str) -> Option<String> {
    CORE.get()?.session_of(wk)
}

/// Posts `text` from `agent` in `person`'s newest one-to-one chat-channel thread with it (`Core::tell`), in the
/// background. A host without channels, or a person without such a thread, gets nothing.
pub fn tell(person: Option<String>, agent: String, text: String) {
    let (Some(core), Ok(rt)) = (CORE.get().cloned(), tokio::runtime::Handle::try_current()) else { return };
    rt.spawn(async move { core.tell(person.as_deref(), &agent, &text).await });
}

/// Whether the thread behind `wk` is one of the channels' (a card's session names it, see `runauth::grant_for_env`).
pub fn has_work_key(wk: &str) -> bool {
    wk.rsplit_once('#').is_some_and(|(key, _)| CORE.get().is_some_and(|core| core.has_thread(key)))
}

/// What an owner run of a channel thread carries as its token's room (`run::owner_token_room`).
#[derive(Debug, PartialEq, Eq)]
pub enum ThreadRoom {
    /// A private thread: no room.
    Private,
    /// Any other: the group's `<connection>:<chat>`, or `channel:<key>` when the chat is unknown.
    Group(String),
}

/// The room an owner run of the thread behind `wk` carries in its token; `None` when `wk` is no channel thread. Every door
/// that starts a run of the thread (its channel run, a card's resume, the wake clock) reads it here, so they agree.
pub fn owner_thread_room(wk: &str) -> Option<ThreadRoom> {
    CORE.get()?.owner_thread_room(wk)
}

/// The Claude sessions of the thread behind `wk`; none without channels.
pub fn thread_sessions(wk: &str) -> Vec<String> {
    CORE.get().map_or_else(Vec::new, |core| core.thread_sessions(wk))
}

/// Starts the channels in the background: nothing happens without hq, or with `channels.enabled` off.
pub fn start(hub: &Arc<Hub>) {
    tokio::spawn(run(hub.clone()));
}

async fn run(hub: Arc<Hub>) {
    let settings = settings::Settings::load();
    if !settings.enabled {
        tracing::info!("channels are off (channels.enabled in config.json)");
        manager::set_off("disabled");
        return;
    }
    let opt_in = opted_in(std::env::var_os(OPT_IN_ENV).as_deref());
    let home = crate::service::data_dir();
    let paths = match prepare(&home, &crate::service::default_data_dir(), opt_in, hq::Paths::discover).await {
        Ok(Some(paths)) => paths,
        Ok(None) => {
            // The Mac app installs its CLI after the host starts, and `kith update` may install the first one later:
            // keep looking, and start the channels once a kernel passes the gate.
            tracing::info!("channels: no kith CLI yet; looking again every {}s", DISCOVER_EVERY.as_secs());
            until_found(DISCOVER_EVERY, hq::Paths::discover).await
        }
        Err(why) => {
            tracing::info!("channels are off: {why}; set {OPT_IN_ENV}=on to run them in this home anyway");
            manager::set_off(why);
            return;
        }
    };
    let judge = judge::Judge::from_hub(hub.clone(), paths.clone());
    let core = Core::new(core::Deps { paths, settings, gate: hub.gate.clone(), judge, backups: hub.backups.clone() });
    // A channel run can ring the person it serves (see `calls::run_env`).
    let calls_hub = hub.clone();
    let _ = core.call_env.set(Box::new(move |agent, person| crate::calls::run_env(&calls_hub, agent, person)));
    tokio::spawn(attachments::prune_daily(core.attachments_root()));
    let _ = CORE.set(core.clone());
    manager::Manager::new(core, Registry::builtin(), manager::Backoff::default()).run().await;
}

/// How often channels look for a kernel while there is none.
const DISCOVER_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// Runs `find` (blocking) every `every` until it gives something.
async fn until_found<T: Send + 'static>(
    every: std::time::Duration,
    find: impl Fn() -> Option<T> + Send + Sync + 'static,
) -> T {
    let find = Arc::new(find);
    loop {
        tokio::time::sleep(every).await;
        let find = find.clone();
        if let Ok(Some(found)) = tokio::task::spawn_blocking(move || find()).await {
            return found;
        }
    }
}

/// Env var that lets a host with a temporary `KITH_SERVE_HOME` run channels anyway.
const OPT_IN_ENV: &str = "KITH_SERVE_CHANNELS";

/// `KITH_SERVE_CHANNELS=on` (or `1`) opts a temporary home in.
fn opted_in(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "on" || v == "1")
}

/// Why channels must not start in `home`: hq-auth and `~/.hq` are global, so a throwaway host would otherwise
/// connect Kai's real bots (second Telegram poller, double Discord answers) and import the bridge's state.
fn home_guard(home: &Path, default: &Path, opt_in: bool) -> Option<&'static str> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    (!opt_in && canon(home) != canon(default)).then_some("temporary home")
}

/// Looks for hq (which is what reads grants and the bridge's state later) only when the home allows channels.
async fn prepare(
    home: &Path,
    default: &Path,
    opt_in: bool,
    discover: impl FnOnce() -> Option<hq::Paths> + Send + 'static,
) -> Result<Option<hq::Paths>, &'static str> {
    if let Some(why) = home_guard(home, default, opt_in) {
        return Err(why);
    }
    Ok(tokio::task::spawn_blocking(discover).await.ok().flatten())
}

#[cfg(test)]
mod discovery_tests {
    use super::until_found;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn a_kernel_that_turns_up_after_startup_starts_the_channels() {
        let tries = Arc::new(AtomicUsize::new(0));
        let seen = tries.clone();
        // Startup found none; the third look finds one.
        let got = until_found(Duration::from_millis(5), move || {
            (seen.fetch_add(1, Ordering::SeqCst) >= 2).then_some("kernel")
        })
        .await;
        assert_eq!(got, "kernel");
        assert_eq!(tries.load(Ordering::SeqCst), 3);
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kith-guard-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn default_home_runs_and_others_do_not() {
        let (default, other) = (tmp("default"), tmp("other"));
        assert_eq!(home_guard(&default, &default, false), None);
        assert_eq!(home_guard(&other, &default, false), Some("temporary home"));
        assert_eq!(home_guard(&other, &default, true), None);
    }

    #[test]
    fn the_opt_in_is_on_or_1() {
        let v = |s: &'static str| Some(std::ffi::OsStr::new(s));
        assert!(opted_in(v("on")) && opted_in(v("1")));
        assert!(!opted_in(v("off")) && !opted_in(v("")) && !opted_in(None));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_default_is_the_default() {
        let default = tmp("sym-default");
        let link = tmp("sym-parent").join("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&default, &link).unwrap();
        assert_eq!(home_guard(&link, &default, false), None);
    }

    #[test]
    fn uncanonicalizable_paths_compare_as_given() {
        let (a, b) = (PathBuf::from("/nonexistent/kith-a"), PathBuf::from("/nonexistent/kith-b"));
        assert_eq!(home_guard(&a, &a, false), None);
        assert_eq!(home_guard(&a, &b, false), Some("temporary home"));
    }

    #[tokio::test]
    async fn a_temporary_home_never_looks_for_hq_unless_opted_in() {
        let (default, other) = (tmp("p-default"), tmp("p-other"));
        let called = Arc::new(AtomicBool::new(false));
        let probe = |called: Arc<AtomicBool>| {
            move || {
                called.store(true, Ordering::SeqCst);
                None
            }
        };
        let off = prepare(&other, &default, false, probe(called.clone())).await;
        assert_eq!(off.unwrap_err(), "temporary home");
        assert!(!called.load(Ordering::SeqCst), "no grants or bridge state may be reached");
        let on = prepare(&other, &default, true, probe(called.clone())).await;
        assert!(on.unwrap().is_none());
        assert!(called.load(Ordering::SeqCst));
        assert!(prepare(&default, &default, false, probe(called)).await.is_ok());
    }
}
