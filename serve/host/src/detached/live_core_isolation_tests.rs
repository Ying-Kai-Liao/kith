//! A unit test's hub never reaches the Kith install of the machine it runs on (`kernel::folders`' test-only block). The proof
//! needs a machine whose home HAS a live core that owns the schedules, so it is made: a temp folder is the "real home" of a
//! child process (`HOME` of the test binary run again, nothing else in its environment), with a core daemon serving that
//! home's folders, `schedules` switched. The child starts a hub with the default link and lets the runner pass; the hub's gate
//! must be `Own`. Without the block the child's folders ARE that home's and its gate is `Core`, which only that core's answer
//! can give: that is the proof (the baseline run failed on it). The daemon's `sched_tick` count not rising is an extra check;
//! it did not rise in the baseline run either. Only the fake home is ever reachable.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::switch::{CoreLink, Gate, Link};
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const CHILD: &str = "detached::live_core_isolation_tests::the_child_with_the_fake_real_home";
const MARK: &str = "KITH_ISOLATION_FAKE_HOME";

fn fake_home() -> PathBuf {
    // A short folder: the core's owner socket is under it.
    PathBuf::from("/tmp").join(format!("kfh-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]))
}

/// What the child's `HOME` makes of the folders when nothing else is set, as `kernel::folders` would without the block.
fn unblocked_folders(home: &std::path::Path) -> kith_kernel::paths::Paths {
    kith_kernel::paths::paths(home, &home.join("kith/kernel"), &|_| None)
}

fn mark_schedules_switched(folders: &kith_kernel::paths::Paths) {
    let at = 1_800_000_000_i64;
    drop(kith_core::start(folders).expect("the fake live core starts"));
    let core = folders.machine.join("core");
    std::fs::create_dir_all(core.join("cutover")).unwrap();
    std::fs::write(core.join("cutover/schedules.switch"), format!("state=switched\nat={at}\n")).unwrap();
    rusqlite::Connection::open(core.join("core.db"))
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('cutover:schedules', ?1)",
            [format!("at={at};digest=")],
        )
        .unwrap();
}

fn count(folders: &kith_kernel::paths::Paths, sql: &str) -> i64 {
    rusqlite::Connection::open(folders.machine.join("core/core.db")).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_hub_with_the_default_link_never_asks_the_core_of_the_real_home() {
    let home = fake_home();
    std::fs::create_dir_all(&home).unwrap();
    let folders = unblocked_folders(&home);
    mark_schedules_switched(&folders);
    let daemon = crate::core_front::serve_for_test(&folders);
    // The control: this core is one that owns the schedules, and asking it says so.
    let said = crate::core_front::call_owner(&folders, "cutover.mayServe", &json!({"module": "schedules"}), true);
    assert!(
        matches!(&said, crate::core_front::Answer::Done(v) if v["ok"] == true),
        "the fake live core owns the schedules"
    );
    let before = count(&folders, "SELECT count(*) FROM sched_tick");

    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--ignored", "--nocapture", "--test-threads=1"])
        .env_clear()
        .env("HOME", &home)
        .env(MARK, &home)
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));

    // The extra check: the fake live core got no tick. A run without the block fails at the next assertion (the child's gate).
    let asked = count(&folders, "SELECT count(*) FROM sched_tick") - before;
    daemon.stop();
    assert_eq!(asked, 0, "the hub asked the fake live core for {asked} schedule ticks: {text}");
    assert!(out.status.success() && text.contains("1 passed"), "the child ran: {text}");
    let _ = std::fs::remove_dir_all(&home);
}

/// Run by the test above as a process of its own whose `HOME` is the fake real home.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by a_hub_with_the_default_link_never_asks_the_core_of_the_real_home, with the fake real home as HOME"]
async fn the_child_with_the_fake_real_home() {
    // Without the marker this is a plain ignored test that does nothing: it never starts a hub on a machine's own home.
    let Some(home) = std::env::var_os(MARK).map(PathBuf::from) else { return };
    assert!(
        std::env::vars_os().all(|(k, _)| {
            let k = k.to_string_lossy();
            let own = k == "HOME" || k == MARK;
            own || !(k.starts_with("KITH_") || k.starts_with("HQ_") || k == "CODEX_HOME" || k == "CLAUDE_CONFIG_DIR")
        }),
        "the child's environment is only HOME and the marker"
    );
    assert!(home.to_string_lossy().starts_with("/tmp/kfh-"), "the marker names a fake home, not a machine's own");
    assert_eq!(kith_kernel::paths::process_home(), home, "HOME is the fake real home");
    let hub = super::switch_tests::hub();
    hub.start().unwrap();
    // A few passes of the runner (one a second); the proof is that it made them, not that nothing went wrong.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let passes = super::runner::PASSES.load(std::sync::atomic::Ordering::SeqCst);
    assert!(passes >= 2, "the runner made {passes} passes");
    let gate = tokio::task::spawn_blocking(|| CoreLink.gate()).await.unwrap();
    assert_eq!(gate, Gate::Own, "the default link found no core in a unit test");
    assert!(
        !crate::core_front::process_folders().machine.starts_with(&home),
        "the process folders are the test process's own"
    );
}
