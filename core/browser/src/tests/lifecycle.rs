//! Clients leaving, a tab changing hands, Chrome ending, downloads and slow readers.

use super::*;
use crate::{Owner, may_close};

#[test]
fn a_client_leaving_closes_its_tabs_and_contexts_and_nobody_elses() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.new_tab(&mut f.chrome, "A");
    b.new_tab(&mut f.chrome, "B");
    let id = a.send("Target.createBrowserContext", json!({}));
    let asked = f.chrome.expect("Target.createBrowserContext");
    f.chrome
        .reply(&asked, json!({ "browserContextId": "ctx-a" }));
    f.chrome.expect("Browser.setDownloadBehavior");
    a.result(id);
    a.leave();
    assert_eq!(
        f.chrome.expect("Target.closeTarget")["params"]["targetId"],
        "A"
    );
    assert_eq!(
        f.chrome.expect("Target.disposeBrowserContext")["params"]["browserContextId"],
        "ctx-a"
    );
    assert_eq!(
        f.chrome.expect("Target.detachFromTarget")["params"]["sessionId"],
        a.root
    );
    assert_eq!(a.why(), Gone::Left);
    assert_eq!(f.mux.clients(), 1);
    // A popup that arrives late is still the gone client's, and is closed.
    let late = json!({ "targetId": "late", "type": "page", "openerId": "A" });
    f.chrome
        .event(None, "Target.targetCreated", json!({ "targetInfo": late }));
    assert_eq!(
        f.chrome.expect("Target.closeTarget")["params"]["targetId"],
        "late"
    );
    b.until_now(&mut f.chrome);
}

#[test]
fn browser_close_closes_only_the_callers_tabs() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.new_tab(&mut f.chrome, "A");
    b.new_tab(&mut f.chrome, "B");
    let id = a.send("Browser.close", json!({}));
    assert_eq!(
        f.chrome.expect("Target.closeTarget")["params"]["targetId"],
        "A"
    );
    f.chrome.expect("Target.detachFromTarget");
    a.result(id);
    assert_eq!(a.why(), Gone::Closed);
    b.until_now(&mut f.chrome);
}

#[test]
fn a_client_that_leaves_during_create_gets_that_tab_closed_when_the_reply_comes() {
    let mut f = start();
    let mut a = f.client();
    a.send("Target.createTarget", json!({}));
    let create = f.chrome.expect("Target.createTarget");
    a.leave();
    f.chrome.expect("Target.detachFromTarget");
    f.chrome.reply(&create, json!({ "targetId": "A" }));
    assert_eq!(
        f.chrome.expect("Target.closeTarget")["params"]["targetId"],
        "A"
    );
}

#[test]
fn a_gone_clients_session_stays_until_what_it_paused_is_let_go() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    b.new_tab(&mut f.chrome, "B");
    f.chrome.attach(&a.root, "a-on-b", page("B"));
    let resume = f.chrome.expect("Runtime.runIfWaitingForDebugger");
    a.leave();
    assert_eq!(a.why(), Gone::Left);
    b.until_now(&mut f.chrome);
    f.chrome.reply(&resume, json!({}));
    let detach = f.chrome.expect("Target.detachFromTarget");
    assert_eq!(detach["params"]["sessionId"], "a-on-b");
    f.chrome.reply(&detach, json!({}));
    assert_eq!(
        f.chrome.expect("Target.detachFromTarget")["params"]["sessionId"],
        a.root
    );
}

#[test]
fn a_tab_handed_to_a_person_loses_focus_emulation_and_outlives_the_client() {
    let mut f = start();
    let mut a = f.client();
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    f.chrome.attach(
        "session-a",
        "worker",
        json!({ "targetId": "w", "type": "worker" }),
    );
    a.recv();
    let tab = f.mux.tabs()[0].clone();
    assert!(may_close(&tab));
    assert!(f.mux.hand_to_person(tab.id));
    let off = f.chrome.expect("Emulation.setFocusEmulationEnabled");
    assert_eq!(
        (&off["sessionId"], &off["params"]["enabled"]),
        (&json!("session-a"), &json!(false))
    );
    for session in ["session-a", "worker"] {
        let id = a.send_on(session, "Runtime.evaluate", json!({}));
        assert_eq!(a.refused(id), "Session with given id not found.");
    }
    f.chrome.reply(&off, json!({}));
    let detach = f.chrome.expect("Target.detachFromTarget");
    assert_eq!(detach["params"]["sessionId"], "session-a");
    f.chrome.event(
        Some(&a.root),
        "Target.detachedFromTarget",
        json!({ "sessionId": "session-a" }),
    );
    assert_eq!(a.recv()["method"], "Target.detachedFromTarget");

    let id = a.send("Target.closeTarget", json!({ "targetId": "A" }));
    a.refused(id);
    // Its popups are the person's too, with no focus emulation and no client told.
    let popup = json!({ "targetId": "P", "type": "page", "openerId": "A" });
    f.chrome
        .event(None, "Target.targetCreated", json!({ "targetInfo": popup }));
    f.chrome.attach(&a.root, "a-on-p", popup);
    f.chrome.expect_release(&a.root, "a-on-p");
    a.leave();
    // Only the session is detached: no tab is closed.
    assert_eq!(
        f.chrome.expect("Target.detachFromTarget")["params"]["sessionId"],
        a.root
    );
    let tabs = f.mux.tabs();
    assert!(
        tabs.len() == 2
            && tabs
                .iter()
                .all(|t| t.owner == Owner::Person && !may_close(t))
    );
}

#[test]
fn chrome_ending_ends_every_client_with_the_reason() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    let id = a.send("Browser.getVersion", json!({}));
    f.chrome.expect("Browser.getVersion");
    let mux = f.mux.clone();
    // Replacing the writer closes the pipe the mux reads.
    f.chrome.to_mux = pipe().unwrap().1;
    let why = "Chrome closed its debugging pipe";
    assert_eq!(a.refused(id), format!("The browser is gone: {why}"));
    for client in [&mut a, &mut b] {
        let last = client.recv();
        assert_eq!(
            (&last["method"], &last["params"]["reason"]),
            (&json!("Inspector.detached"), &json!(why))
        );
        assert_eq!(client.why(), Gone::ChromeGone(why.into()));
    }
    assert_eq!(mux.wait(), why);
    assert_eq!(mux.clients(), 0);
}

#[test]
fn a_client_that_sends_something_else_is_dropped() {
    let mut f = start();
    let mut a = f.client();
    a.send_raw(b"not json");
    f.chrome.expect("Target.detachFromTarget");
    assert_eq!(a.why(), Gone::Protocol);
}

#[test]
fn a_client_that_stops_reading_is_dropped_and_slows_nobody() {
    let mut f = start_with(16, 128 << 20);
    let (mut slow, unread) = f.client_reading(false);
    let mut b = f.client();
    slow.send("Target.createTarget", json!({}));
    let create = f.chrome.expect("Target.createTarget");
    f.chrome.reply(&create, json!({ "targetId": "S" }));
    slow.send("Target.attachToTarget", json!({ "targetId": "S" }));
    let asked = f.chrome.expect("Target.attachToTarget");
    f.chrome.attach(&slow.root, "session-s", page("S"));
    f.chrome.expect("Emulation.setFocusEmulationEnabled");
    f.chrome.reply(&asked, json!({ "sessionId": "session-s" }));
    let big = "x".repeat(64 * 1024);
    for _ in 0..40 {
        f.chrome.event(
            Some("session-s"),
            "Network.dataReceived",
            json!({ "data": big }),
        );
    }
    assert_eq!(
        f.chrome.expect("Target.closeTarget")["params"]["targetId"],
        "S"
    );
    f.chrome.expect("Target.detachFromTarget");
    assert_eq!(slow.why(), Gone::SlowReader);
    b.until_now(&mut f.chrome);
    drop(unread);
}

#[test]
fn a_download_lands_in_the_asking_clients_folder_and_only_it_hears() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    let folders: Vec<PathBuf> = ["a", "b"]
        .iter()
        .map(|n| f.downloads.join(format!("client-{n}")))
        .collect();
    for (client, (behavior, folder)) in [&mut a, &mut b]
        .into_iter()
        .zip([("allowAndName", &folders[0]), ("allow", &folders[1])])
    {
        let params = json!({ "behavior": behavior, "downloadPath": folder, "eventsEnabled": true });
        let id = client.send("Browser.setDownloadBehavior", params);
        client.result(id);
    }
    a.new_tab(&mut f.chrome, "A");
    b.new_tab(&mut f.chrome, "B");
    for (guid, frame) in [("g-a", "A"), ("g-b", "B")] {
        let begins = json!({ "frameId": frame, "guid": guid, "suggestedFilename": "report.txt" });
        f.chrome.event(None, "Browser.downloadWillBegin", begins);
        std::fs::write(f.downloads.join(guid), frame).unwrap();
    }
    b.until_now(&mut f.chrome);
    let id = b.send("Browser.cancelDownload", json!({ "guid": "g-a" }));
    assert_eq!(b.refused(id), "No download item found");
    for guid in ["g-a", "g-b"] {
        let done = json!({ "guid": guid, "state": "completed" });
        f.chrome.event(None, "Browser.downloadProgress", done);
    }
    for (client, (guid, name, body)) in [&mut a, &mut b]
        .into_iter()
        .zip([("g-a", "g-a", "A"), ("g-b", "report.txt", "B")])
    {
        let mine = client.until_now(&mut f.chrome);
        let done = mine
            .iter()
            .find(|m| m["method"] == "Browser.downloadProgress")
            .unwrap();
        assert_eq!(done["params"]["guid"], guid);
        let path = PathBuf::from(done["params"]["filePath"].as_str().unwrap());
        assert!(path.ends_with(name));
        assert_eq!(std::fs::read_to_string(path).unwrap(), body);
        assert!(
            mine.iter()
                .all(|m| m["params"]["guid"] != if guid == "g-a" { "g-b" } else { "g-a" })
        );
    }
}

#[test]
fn a_denied_download_is_cancelled_and_a_folder_must_be_absolute() {
    let mut f = start();
    let mut a = f.client();
    let params = json!({ "behavior": "allow", "downloadPath": "relative" });
    let id = a.send("Browser.setDownloadBehavior", params);
    a.refused(id);
    let id = a.send("Browser.setDownloadBehavior", json!({ "behavior": "deny" }));
    a.result(id);
    a.new_tab(&mut f.chrome, "A");
    let begins = json!({ "frameId": "A", "guid": "g", "suggestedFilename": "x" });
    f.chrome.event(None, "Browser.downloadWillBegin", begins);
    assert_eq!(
        f.chrome.expect("Browser.cancelDownload")["params"]["guid"],
        "g"
    );
}
