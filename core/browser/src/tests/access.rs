//! What a client may see and touch.

use super::*;

#[test]
fn the_same_id_from_two_clients_reaches_each_its_own_answer() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.send_as(7, None, "Browser.getVersion", json!({}));
    let first = f.chrome.recv();
    b.send_as(7, None, "Browser.getVersion", json!({}));
    let second = f.chrome.recv();
    assert_ne!(first["id"], second["id"]);
    assert_eq!(
        (&first["sessionId"], &second["sessionId"]),
        (&json!(a.root), &json!(b.root))
    );
    f.chrome.reply(&second, json!({ "product": "b" }));
    f.chrome.reply(&first, json!({ "product": "a" }));
    for (client, product) in [(&mut a, "a"), (&mut b, "b")] {
        let got = client.recv();
        assert_eq!(got, json!({ "id": 7, "result": { "product": product } }));
    }
}

#[test]
fn another_clients_tab_cannot_be_named_listed_or_reached_through_its_session() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");

    // A second browser session is under the same filter.
    let id = b.send("Target.attachToBrowserTarget", json!({}));
    let asked = f.chrome.expect("Target.attachToBrowserTarget");
    f.chrome.attach(
        &b.root,
        "nested-b",
        json!({ "targetId": "browser", "type": "browser" }),
    );
    f.chrome.reply(&asked, json!({ "sessionId": "nested-b" }));
    assert_eq!(b.recv()["method"], "Target.attachedToTarget");
    assert_eq!(b.result(id)["sessionId"], "nested-b");

    for session in [b.root.clone(), "nested-b".to_owned()] {
        let on = (session != b.root).then_some(session.as_str());
        for (id, method) in [
            "Target.attachToTarget",
            "Target.closeTarget",
            "Target.activateTarget",
            "Target.getTargetInfo",
            "Browser.getWindowForTarget",
        ]
        .into_iter()
        .enumerate()
        {
            b.send_as(100 + id as u64, on, method, json!({ "targetId": "A" }));
            assert_eq!(
                b.refused(100 + id as u64),
                "No target with given id found",
                "{method}"
            );
        }
        b.send_as(200, on, "Target.getTargets", json!({}));
        let asked = f.chrome.expect("Target.getTargets");
        f.chrome.reply(
            &asked,
            json!({ "targetInfos": [page("A"), page("person")] }),
        );
        assert_eq!(b.result(200)["targetInfos"], json!([]));
    }
    // Neither can it use the other's session, or be told of it.
    for session in ["session-a", a.root.as_str()] {
        let id = b.send_on(session, "Runtime.evaluate", json!({ "expression": "1" }));
        assert_eq!(b.refused(id), "Session with given id not found.");
        let id = b.send("Target.detachFromTarget", json!({ "sessionId": session }));
        assert_eq!(b.refused(id), "Session with given id not found.");
    }
    let info = json!({ "targetInfo": page("A") });
    f.chrome
        .event(Some(&b.root), "Target.targetCreated", info.clone());
    f.chrome
        .event(Some("nested-b"), "Target.targetInfoChanged", info);
    f.chrome.event(
        Some(&b.root),
        "Target.targetCrashed",
        json!({ "targetId": "A" }),
    );
    f.chrome.event(
        Some(&b.root),
        "Target.targetDestroyed",
        json!({ "targetId": "A" }),
    );
    f.chrome
        .event(Some("nested-b"), "Network.requestWillBeSent", json!({}));
    assert_eq!(b.until_now(&mut f.chrome), Vec::<Value>::new());
}

#[test]
fn what_signs_everyone_out_or_reaches_past_a_tab_is_a_real_error() {
    let mut f = start();
    let mut a = f.client();
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    for method in [
        "Storage.clearCookies",
        "Network.clearBrowserCookies",
        "Storage.clearDataForOrigin",
        "Storage.clearDataForStorageKey",
        "Browser.resetPermissions",
        "Browser.crash",
        "Target.exposeDevToolsProtocol",
        "Target.setRemoteLocations",
        "Target.sendMessageToTarget",
        "Target.autoAttachRelated",
    ] {
        let id = a.send(method, json!({}));
        assert_eq!(a.refused(id), "Not allowed in a shared browser", "{method}");
        let id = a.send_on("session-a", method, json!({}));
        assert_eq!(a.refused(id), "Not allowed in a shared browser", "{method}");
    }
    let id = a.send("Fetch.enable", json!({}));
    a.refused(id);
    // Cookies are set and read, and none of the refusals reached Chrome.
    for method in ["Storage.setCookies", "Storage.getCookies"] {
        let id = a.send(method, json!({ "cookies": [] }));
        let asked = f.chrome.expect(method);
        f.chrome.reply(&asked, json!({}));
        a.result(id);
    }
}

#[test]
fn another_clients_context_cannot_be_used_or_disposed() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    let id = a.send("Target.createBrowserContext", json!({}));
    let asked = f.chrome.expect("Target.createBrowserContext");
    assert_eq!(asked["params"]["disposeOnDetach"], false);
    f.chrome
        .reply(&asked, json!({ "browserContextId": "ctx-a" }));
    let downloads = f.chrome.expect("Browser.setDownloadBehavior");
    assert_eq!(downloads["params"]["browserContextId"], "ctx-a");
    a.result(id);
    for method in [
        "Target.createTarget",
        "Target.disposeBrowserContext",
        "Storage.getCookies",
        "Storage.setCookies",
    ] {
        let id = b.send(method, json!({ "browserContextId": "ctx-a" }));
        assert!(
            b.refused(id).starts_with("Failed to find context"),
            "{method}"
        );
    }
    let id = b.send("Target.getBrowserContexts", json!({}));
    let asked = f.chrome.expect("Target.getBrowserContexts");
    f.chrome
        .reply(&asked, json!({ "browserContextIds": ["ctx-a"] }));
    assert_eq!(b.result(id)["browserContextIds"], json!([]));
    // A parameter list instead of an object is not read by position.
    let id = b.send("Target.closeTarget", json!(["A"]));
    assert_eq!(b.refused(id), "Invalid parameters");
}

#[test]
fn popups_of_an_owned_tab_are_owned_however_they_name_it() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    // A cross-site iframe is a child target of the page, and a popup from it names only that frame.
    let iframe = json!({ "targetId": "frame", "type": "iframe", "url": "http://other.test/" });
    f.chrome.attach("session-a", "session-frame", iframe);
    f.chrome.event(
        Some("session-a"),
        "Page.frameAttached",
        json!({ "frameId": "inline" }),
    );
    let popups = [
        json!({ "targetId": "B", "type": "page", "openerId": "A" }),
        json!({ "targetId": "C", "type": "page", "openerFrameId": "frame" }),
        json!({ "targetId": "D", "type": "page", "parentFrameId": "inline" }),
        json!({ "targetId": "E", "type": "page", "openerId": "B" }),
    ];
    for popup in &popups {
        f.chrome
            .event(None, "Target.targetCreated", json!({ "targetInfo": popup }));
    }
    for popup in &popups {
        f.chrome.event(
            Some(&a.root),
            "Target.targetCreated",
            json!({ "targetInfo": popup }),
        );
        f.chrome.event(
            Some(&b.root),
            "Target.targetCreated",
            json!({ "targetInfo": popup }),
        );
    }
    let seen: Vec<Value> = a
        .until_now(&mut f.chrome)
        .into_iter()
        .filter(|m| m["method"] == "Target.targetCreated")
        .map(|m| m["params"]["targetInfo"]["targetId"].clone())
        .collect();
    assert_eq!(seen, ["B", "C", "D", "E"]);
    assert_eq!(b.until_now(&mut f.chrome), Vec::<Value>::new());
    let tabs = f.mux.tabs();
    assert_eq!(tabs.len(), 5);
    assert!(
        tabs.iter()
            .all(|t| t.owner == crate::Owner::Client(a.id) && t.run == "run-1")
    );
}

#[test]
fn a_crash_and_a_move_to_a_new_target_stay_with_the_owner() {
    let mut f = start();
    let mut a = f.client();
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    let id = f.mux.tabs()[0].id;
    f.chrome.event(
        Some(&a.root),
        "Target.targetCreated",
        json!({ "targetInfo": page("A") }),
    );
    f.chrome.event(
        Some(&a.root),
        "Target.targetCrashed",
        json!({ "targetId": "A" }),
    );
    f.chrome
        .event(Some("session-a"), "Inspector.targetCrashed", json!({}));
    let methods: Vec<Value> = a
        .until_now(&mut f.chrome)
        .into_iter()
        .map(|m| m["method"].clone())
        .collect();
    assert_eq!(
        methods,
        [
            "Target.targetCreated",
            "Target.targetCrashed",
            "Inspector.targetCrashed"
        ]
    );

    let moved = json!({ "frame": { "id": "A2" } });
    f.chrome
        .event(Some("session-a"), "Page.frameNavigated", moved);
    f.chrome.event(
        None,
        "Target.targetCreated",
        json!({ "targetInfo": page("A2") }),
    );
    f.chrome
        .event(None, "Target.targetDestroyed", json!({ "targetId": "A" }));
    a.until_now(&mut f.chrome);
    let tabs = f.mux.tabs();
    assert_eq!(
        (tabs.len(), tabs[0].id, tabs[0].target.as_str()),
        (1, id, "A2")
    );
}

#[test]
fn a_tab_is_brought_forward_or_resized_in_name_only() {
    let mut f = start();
    let mut a = f.client();
    let id = a.send(
        "Target.createTarget",
        json!({ "url": "about:blank", "background": false }),
    );
    let create = f.chrome.expect("Target.createTarget");
    assert_eq!(create["params"]["background"], true);
    f.chrome.reply(&create, json!({ "targetId": "A" }));
    a.result(id);
    a.attach(&mut f.chrome, "A", "session-a");
    let id = a.send_on("session-a", "Page.bringToFront", json!({}));
    a.result(id);
    for (method, params) in [
        ("Target.activateTarget", json!({ "targetId": "A" })),
        (
            "Browser.setWindowBounds",
            json!({ "windowId": 1, "bounds": {} }),
        ),
    ] {
        let id = a.send(method, params);
        a.result(id);
    }
    // None of them reached Chrome.
    a.until_now(&mut f.chrome);
}
