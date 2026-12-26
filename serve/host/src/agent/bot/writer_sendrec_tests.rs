//! A person's message with a send record (`sendrec`) when the host dies under it and the session then loads wider: it is told
//! by its own mark, never by a "Kith restarted" notice, then or later, and only a retry sends it again. That holds before the
//! prompt, with no sign, and once the engine had started on it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{
    Caller, Duration, Instant, PLAIN_DROP, Rig, a_hosts_runtime, a_thread_to_reload, drop_process, events, flag,
    host_dies, prompts, received, said, start_a_new_host, test_rig,
};
use serde_json::{Value, json};

const TEXT: &str = "cut off here";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// The message found its session wider, and the host goes before the new one is claimed: nothing was written.
    Starting,
    /// The prompt was written and the agent gave no sign.
    Sending,
    /// The agent had started on it: the resume finds the session wider.
    Received,
}

/// The message's entry, as the chat (or its thread) holds it.
fn message(rig: &Rig, root: Option<&str>) -> (String, Value) {
    let rows = match root {
        Some(root) => rig.hub.store.thread("a", root, 300),
        None => rig.hub.store.history("a", i64::MAX, 300),
    };
    let entry = rows.unwrap().into_iter().find(|e| e.data["text"] == TEXT).unwrap();
    (entry.id, entry.data)
}

/// The sessions prompted, in order.
fn prompted(rig: &Rig) -> Vec<String> {
    events(rig).iter().filter_map(|e| e.strip_prefix("prompt ").map(str::to_owned)).collect()
}

fn a_held_message_is_told_by_its_mark(thread: bool, at: At) {
    let case = format!("thread: {thread}, {at:?}");
    let state = match at {
        At::Starting => "notSent",
        At::Sending => "maybeSent",
        At::Received => "unfinished",
    };
    let mut host = a_hosts_runtime();
    let (died_tx, died_rx) = std::sync::mpsc::channel::<()>();
    let (mut rig, root, before) = host.block_on(async {
        let rig = test_rig();
        flag(&rig, "can-close");
        rig.distinct_sessions("a");
        let root = if thread {
            Some(a_thread_to_reload(&rig).await)
        } else {
            rig.send("a", "the blue door").await;
            rig.until("its end", |r| r.turn_state(1) == "done").await;
            rig.until("its claim's end", |r| r.live_claims() == 0).await;
            None
        };
        let before = said(&rig, "a", root.as_deref());
        match at {
            At::Starting => {
                drop_process(&rig).await;
                flag(&rig, "wider-load");
                rig.after("hostclaim.report", move || {
                    died_tx.send(()).unwrap();
                    loop {
                        std::thread::sleep(Duration::from_secs(3600));
                    }
                });
            }
            At::Sending => flag(&rig, "hang-silent-once"),
            At::Received => flag(&rig, "hang-once"),
        }
        let asked = prompts(&rig).len();
        let mut send = json!({"botId": "a", "text": TEXT});
        if let Some(root) = &root {
            send["threadId"] = json!(root);
        }
        crate::api::dispatch(&rig.hub, &Caller::Local, "send", send).await.unwrap();
        let by = Instant::now() + Duration::from_secs(30);
        loop {
            let there = match at {
                At::Starting => died_rx.try_recv().is_ok(),
                At::Sending => prompts(&rig).len() > asked,
                At::Received => prompts(&rig).len() > asked && received(&rig),
            };
            if there {
                break;
            }
            assert!(Instant::now() < by, "{case}: never got to the death");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        (rig, root, before)
    });
    host_dies(host, &rig);
    flag(&rig, "wider-load");
    let new = |rig: &Rig| said(rig, "a", root.as_deref())[before.len()..].to_vec();
    let count = prompts(&rig).len();
    let dropped = format!("{PLAIN_DROP} The interrupted work was not resumed.");
    let at_restart: &[&str] = if at == At::Received { &[dropped.as_str()] } else { &[] };
    let next: &[&str] = if at == At::Received { at_restart } else { &[PLAIN_DROP] };
    let held = |rig: &Rig| {
        let (_, data) = message(rig, root.as_deref());
        assert_eq!((data["status"].as_str(), data["send"]["state"].as_str()), (Some("failed"), Some(state)), "{case}");
        assert_eq!(new(rig), at_restart, "{case}: the mark alone tells it");
        assert_eq!(prompts(rig).len(), count, "{case}: nothing resent");
    };
    for _restart in 0..2 {
        host = a_hosts_runtime();
        host.block_on(async {
            start_a_new_host(&mut rig);
            tokio::time::sleep(Duration::from_secs(2)).await;
            held(&rig);
        });
        host_dies(host, &rig);
    }
    host = a_hosts_runtime();
    host.block_on(async {
        start_a_new_host(&mut rig);
        let old = prompted(&rig).pop().unwrap();
        // The next message first: it brings the plain notice of the dropped session, and no stale one about the held message.
        let mut send = json!({"botId": "a", "text": "go on"});
        if let Some(root) = &root {
            send["threadId"] = json!(root);
        }
        crate::api::dispatch(&rig.hub, &Caller::Local, "send", send).await.unwrap();
        rig.until("the answer", |r| prompts(r).len() == count + 1).await;
        rig.until("its end", |r| r.live_claims() == 0).await;
        assert_eq!(new(&rig), next, "{case}: the next message");
        let (id, data) = message(&rig, root.as_deref());
        assert_eq!(data["send"]["state"], state, "{case}: still held");
        let retry = json!({"botId": "a", "entryId": id});
        crate::api::dispatch(&rig.hub, &Caller::Local, "retrySend", retry).await.unwrap();
        rig.until("the retry", |r| prompts(r).len() == count + 2).await;
        rig.until("its end", |r| r.live_claims() == 0).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(prompts(&rig).len(), count + 2, "{case}: sent once");
        assert!(prompts(&rig).pop().unwrap().contains(TEXT), "{case}");
        assert_ne!(prompted(&rig).pop().unwrap(), old, "{case}: on the new session");
        assert_eq!(message(&rig, root.as_deref()).1["status"], "sent", "{case}");
        assert_eq!(new(&rig), next, "{case}: after the retry");
    });
}

#[test]
fn a_main_chat_message_never_written_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(false, At::Starting);
}

#[test]
fn a_thread_message_never_written_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(true, At::Starting);
}

#[test]
fn a_main_chat_message_with_no_sign_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(false, At::Sending);
}

#[test]
fn a_thread_message_with_no_sign_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(true, At::Sending);
}

#[test]
fn a_main_chat_message_the_engine_had_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(false, At::Received);
}

#[test]
fn a_thread_message_the_engine_had_is_told_by_its_mark_and_sent_once_by_a_retry() {
    a_held_message_is_told_by_its_mark(true, At::Received);
}
