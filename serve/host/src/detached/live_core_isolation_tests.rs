//! A unit test's hub never reaches the Kith install of the machine it runs on (`kernel::folders`' test-only block). The proof
//! needs a machine whose home HAS a live core that owns the schedules, so it is made: a temp folder is the "real home" of a
//! child process (`HOME` of the test binary run again, nothing else in its environment), with a core daemon serving that
//! home's folders, `schedules` switched. The child starts a hub with the default link and lets the runner pass; the daemon
//! must have been asked nothing and the hub's gate must be `Own`. Without the block the child's folders ARE that home's,
//! the gate is `Core`, and the runner's `schedule.tick` is recorded (`sched_tick`). Only the fake home is ever reachable.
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
        .execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('cutover:schedules', ?1)", [format!("at={at};digest=")])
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
    assert!(out.status.success() && text.contains("1 passed"), "the child ran: {text}");

    assert_eq!(count(&folders, "SELECT count(*) FROM sched_tick"), before, "the hub asked the live core for no tick");
    daemon.stop();
    let _ = std::fs::remove_dir_all(&home);
}

/// Run by the test above as a process of its own whose `HOME` is the fake real home.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by a_hub_with_the_default_link_never_asks_the_core_of_the_real_home, with the fake real home as HOME"]
async fn the_child_with_the_fake_real_home() {
    let home = PathBuf::from(std::env::var_os(MARK).expect("run by the parent test"));
    assert_eq!(kith_kernel::paths::process_home(), home, "HOME is the fake real home");
    let hub = super::switch_tests::hub();
    hub.start().unwrap();
    // A few passes of the runner (one a second).
    tokio::time::sleep(Duration::from_secs(4)).await;
    let gate = tokio::task::spawn_blocking(|| CoreLink.gate()).await.unwrap();
    assert_eq!(gate, Gate::Own, "the default link found no core in a unit test");
    assert!(
        !crate::core_front::process_folders().machine.starts_with(&home),
        "the process folders are the test process's own"
    );
}
