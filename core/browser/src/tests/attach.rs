//! Auto-attach: a client's `setAutoAttach` is real, so Chrome pauses other people's new targets for it too.

use super::*;

fn auto_attach(f: &mut Fake, client: &mut Client) {
    let params = json!({ "autoAttach": true, "waitForDebuggerOnStart": true });
    let id = client.send("Target.setAutoAttach", params);
    let asked = f.chrome.expect("Target.setAutoAttach");
    assert_eq!(
        (&asked["sessionId"], &asked["params"]["flatten"]),
        (&json!(client.root), &json!(true))
    );
    f.chrome.reply(&asked, json!({}));
    client.result(id);
}

#[test]
fn another_owners_paused_target_is_resumed_then_detached_and_never_shown() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    a.new_tab(&mut f.chrome, "A");
    auto_attach(&mut f, &mut b);
    f.chrome.attach(&b.root, "b-on-a", page("A"));
    let resume = f.chrome.expect("Runtime.runIfWaitingForDebugger");
    assert_eq!(resume["sessionId"], "b-on-a");
    // Nothing more until Chrome answered: a detach that overtakes the resume leaves a worker paused.
    b.until_now(&mut f.chrome);
    f.chrome.reply(&resume, json!({}));
    let detach = f.chrome.expect("Target.detachFromTarget");
    assert_eq!(detach["params"]["sessionId"], "b-on-a");
    f.chrome
        .event(Some("b-on-a"), "Runtime.consoleAPICalled", json!({}));
    f.chrome.event(
        Some(&b.root),
        "Target.detachedFromTarget",
        json!({ "sessionId": "b-on-a" }),
    );
    f.chrome.reply(&detach, json!({}));
    assert_eq!(b.until_now(&mut f.chrome), Vec::<Value>::new());
}

#[test]
fn a_new_page_waits_for_the_create_in_flight_and_its_owner_hears_of_it_first_and_once() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    auto_attach(&mut f, &mut a);
    auto_attach(&mut f, &mut b);
    let id = a.send("Target.createTarget", json!({}));
    let create = f.chrome.expect("Target.createTarget");
    f.chrome.event(
        None,
        "Target.targetCreated",
        json!({ "targetInfo": page("A") }),
    );
    f.chrome.attach(&a.root, "a-on-a", page("A"));
    f.chrome.attach(&b.root, "b-on-a", page("A"));
    // Nobody knows yet whose it is: neither shown nor released.
    assert_eq!(a.until_now(&mut f.chrome), Vec::<Value>::new());
    assert_eq!(b.until_now(&mut f.chrome), Vec::<Value>::new());

    f.chrome.reply(&create, json!({ "targetId": "A" }));
    let focus = f.chrome.expect("Emulation.setFocusEmulationEnabled");
    assert_eq!(focus["sessionId"], "a-on-a");
    f.chrome.expect_release(&b.root, "b-on-a");
    let attached = a.recv();
    assert_eq!(attached["method"], "Target.attachedToTarget");
    assert_eq!(attached["params"]["sessionId"], "a-on-a");
    assert_eq!(a.result(id)["targetId"], "A");
    assert_eq!(a.until_now(&mut f.chrome), Vec::<Value>::new());
    assert_eq!(b.until_now(&mut f.chrome), Vec::<Value>::new());
}

#[test]
fn two_clients_creating_at_once_each_get_their_own_whatever_order_chrome_answers_in() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    let id_a = a.send("Target.createTarget", json!({}));
    let create_a = f.chrome.expect("Target.createTarget");
    let id_b = b.send("Target.createTarget", json!({}));
    let create_b = f.chrome.expect("Target.createTarget");
    for (client, session, target) in [
        (&a.root, "a-on-a", "A"),
        (&a.root, "a-on-b", "B"),
        (&b.root, "b-on-a", "A"),
        (&b.root, "b-on-b", "B"),
    ] {
        f.chrome.attach(client, session, page(target));
    }
    f.chrome.reply(&create_b, json!({ "targetId": "B" }));
    // B is known now: shown to its owner, released for the other. A still waits.
    assert_eq!(
        f.chrome.expect("Runtime.runIfWaitingForDebugger")["sessionId"],
        "a-on-b"
    );
    assert_eq!(
        f.chrome.expect("Emulation.setFocusEmulationEnabled")["sessionId"],
        "b-on-b"
    );
    assert_eq!(b.recv()["params"]["sessionId"], "b-on-b");
    b.result(id_b);
    f.chrome.reply(&create_a, json!({ "targetId": "A" }));
    assert_eq!(
        f.chrome.expect("Emulation.setFocusEmulationEnabled")["sessionId"],
        "a-on-a"
    );
    assert_eq!(
        f.chrome.expect("Runtime.runIfWaitingForDebugger")["sessionId"],
        "b-on-a"
    );
    assert_eq!(a.recv()["params"]["sessionId"], "a-on-a");
    a.result(id_a);
}

#[test]
fn a_target_nobody_is_making_is_released_once_no_earlier_create_is_in_flight() {
    let mut f = start();
    let (mut a, mut b) = (f.client(), f.client());
    let id = a.send("Target.createTarget", json!({}));
    let create = f.chrome.expect("Target.createTarget");
    f.chrome.attach(&b.root, "b-on-person", page("person"));
    b.until_now(&mut f.chrome);
    // A create sent afterwards cannot be what made it, so it does not keep it waiting.
    let later = a.send("Target.createTarget", json!({}));
    let second = f.chrome.expect("Target.createTarget");
    f.chrome.reply(&create, json!({ "targetId": "A" }));
    f.chrome.expect_release(&b.root, "b-on-person");
    a.result(id);
    f.chrome.reply(&second, json!({ "targetId": "B" }));
    a.result(later);
}

#[test]
fn a_shared_worker_is_released_for_everyone_and_handed_to_nobody() {
    let mut f = start();
    let mut a = f.client();
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    for kind in ["service_worker", "shared_worker"] {
        let info = json!({ "targetId": kind, "type": kind, "openerId": "A" });
        for on in [a.root.clone(), "session-a".to_owned()] {
            f.chrome.attach(&on, "worker", info.clone());
            f.chrome.expect_release(&on, "worker");
        }
        f.chrome.event(
            Some(&a.root),
            "Target.targetCreated",
            json!({ "targetInfo": info }),
        );
        assert_eq!(a.until_now(&mut f.chrome), Vec::<Value>::new());
    }
}

#[test]
fn a_clients_own_frames_and_workers_are_its_to_use() {
    let mut f = start();
    let mut a = f.client();
    a.new_tab(&mut f.chrome, "A");
    a.attach(&mut f.chrome, "A", "session-a");
    f.chrome.attach(
        "session-a",
        "worker",
        json!({ "targetId": "w", "type": "worker" }),
    );
    let got = a.recv();
    assert_eq!(
        (&got["method"], &got["sessionId"]),
        (&json!("Target.attachedToTarget"), &json!("session-a"))
    );
    let id = a.send_on("worker", "Runtime.evaluate", json!({}));
    let asked = f.chrome.expect("Runtime.evaluate");
    f.chrome.reply(&asked, json!({}));
    a.result(id);
}

#[test]
fn a_command_on_a_session_that_detaches_is_answered_with_an_error() {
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
    let on_page = a.send_on("session-a", "Runtime.evaluate", json!({}));
    f.chrome.expect("Runtime.evaluate");
    let on_child = a.send_on("worker", "Runtime.evaluate", json!({}));
    f.chrome.expect("Runtime.evaluate");
    let detached = json!({ "sessionId": "session-a" });
    f.chrome
        .event(Some(&a.root), "Target.detachedFromTarget", detached);
    let mut lost = [a.refused(on_page), a.refused(on_child)];
    lost.sort();
    assert_eq!(lost, ["Session with given id not found."; 2]);
    assert_eq!(a.recv()["method"], "Target.detachedFromTarget");
}
