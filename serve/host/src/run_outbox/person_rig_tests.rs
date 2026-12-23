//! The same delivery against the real kith-auth: the chat it makes is the one the person's app opens, and taking the
//! agent away stops it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::api::devices::Caller;
use crate::api::dispatch;
use crate::api::rig::Rig;
use crate::remote::members::{self, Listed};

async fn sam(r: &Rig) -> Caller {
    let made = dispatch(&r.hub, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}}))
        .await
        .unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().into(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    r.device("sam-phone", Some("sam"))
}

async fn send(r: &Rig, run: &str, text: &str) {
    let root = r.dir.join("outbox");
    std::fs::create_dir_all(root.join(run)).unwrap();
    std::fs::write(
        root.join(format!("{run}.json")),
        json!({"agent": "house", "person": "sam", "via": "schedule", "job": "news"}).to_string(),
    )
    .unwrap();
    std::fs::write(root.join(run).join("1.json"), json!({"as": "house", "text": text}).to_string()).unwrap();
    let hub = r.hub.clone();
    tokio::task::spawn_blocking(move || drain(&hub, &root, &|_| None)).await.unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_chat_made_for_a_run_is_the_one_they_open_and_unsharing_stops_it() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let phone = sam(&r).await;
    send(&r, "sched-house-news-1", "the news").await;

    let opened = dispatch(&r.hub, &phone, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = opened["bot"]["id"].as_str().unwrap().to_owned();
    let got = r.hub.store.history(&chat, i64::MAX, 10).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].data["text"], "the news");

    r.auth(&["member", "house", "sam", "--rm"]);
    send(&r, "sched-house-news-2", "after").await;
    assert_eq!(r.hub.store.history(&chat, i64::MAX, 10).unwrap().len(), 1, "nothing after the share is gone");
}
