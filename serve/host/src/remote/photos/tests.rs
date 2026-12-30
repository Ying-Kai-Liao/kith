//! The fetch itself against a raw local server (so a body can come with any length header, or none), and the rows'
//! rules that need no pull. The lifecycle through real pulls is `api/room_photo_tests.rs`.

#![allow(clippy::unwrap_used)]

use super::*;
use crate::remote::identity::Identity;
use crate::store::Store;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn hub() -> Arc<Hub> {
    let dir = std::env::temp_dir().join(format!("kith-photos-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    Hub::new(store, "host".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0)
}

fn hex(data: &[u8]) -> String {
    digest_hex(&crypto::sha256(&[data]))
}

fn answer(kind: &str, data: &[u8]) -> Vec<u8> {
    serde_json::to_vec(&json!({"type": kind, "data": crypto::b64(data)})).unwrap()
}

/// Answers every request with `status`, `headers` and `body`, then closes; how many requests came.
async fn server(status: u16, headers: &'static str, body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            count.fetch_add(1, Ordering::SeqCst);
            let body = body.clone();
            tokio::spawn(async move {
                let mut asked = [0; 4096];
                let _ = socket.read(&mut asked).await;
                let head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n{headers}\r\n");
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (base, hits)
}

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 1];
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x02";
const WEBP: &[u8] = b"RIFF\x04\0\0\0WEBP";

#[test]
fn only_the_photo_asked_for_in_a_kind_it_really_is_is_kept() {
    for (kind, data) in [("image/jpeg", JPEG), ("image/png", PNG), ("image/webp", WEBP)] {
        let photo = check(&hex(data), &answer(kind, data)).unwrap();
        assert_eq!((photo.kind.as_str(), photo.data.as_slice()), (kind, data), "kept as it came");
    }
    let refused = |hash: String, body: Vec<u8>| check(&hash, &body).err().unwrap();
    assert_eq!(refused(hex(JPEG), answer("image/gif", JPEG)), "not the kind it says it is");
    assert_eq!(refused(hex(JPEG), answer("image/png", JPEG)), "not the kind it says it is");
    assert_eq!(refused(hex(b"GIF89a"), answer("image/gif", b"GIF89a")), "not a kind of picture that is kept");
    assert_eq!(refused(hex(PNG), answer("image/jpeg", JPEG)), "not the photo that was asked for");
    assert_eq!(refused(hex(JPEG), b"{}".to_vec()), "unreadable");
    let mut big = JPEG.to_vec();
    big.resize(MAX_BYTES + 1, 0);
    assert_eq!(refused(hex(&big), answer("image/jpeg", &big)), "too big");
    big.truncate(MAX_BYTES);
    assert!(check(&hex(&big), &answer("image/jpeg", &big)).is_ok(), "the limit itself is kept");
    assert!(answer("image/jpeg", &big).len() <= MAX_BODY, "and its answer is read whole");
}

#[test]
fn a_hash_is_64_lowercase_hex_and_nothing_else() {
    assert!(is_hash(&"a1".repeat(32)));
    for bad in ["", "a1", &"A1".repeat(32), &"a1".repeat(33), &format!("../{}", "a".repeat(61))] {
        assert!(!is_hash(bad), "{bad}");
    }
}

#[tokio::test]
async fn a_body_over_the_cap_is_given_up_on_whatever_its_length_header_says() {
    let h = hub();
    let huge = vec![b' '; MAX_BODY * 4];
    // No length at all: only reading with a limit can stop it.
    let (base, _) = server(200, "", huge.clone()).await;
    assert_eq!(read(&h, &base, &hex(JPEG)).await.err(), Some("too big"));
    let (base, _) = server(200, "Content-Length: 99999999\r\n", huge).await;
    assert_eq!(read(&h, &base, &hex(JPEG)).await.err(), Some("too big"));
    // A length that promises less than is sent cuts the answer short, which reads as nothing.
    let (base, _) = server(200, "Content-Length: 5\r\n", answer("image/jpeg", JPEG)).await;
    assert_eq!(read(&h, &base, &hex(JPEG)).await.err(), Some("unreadable"));
}

#[tokio::test]
async fn two_fetches_at_once_ask_once_and_a_refusal_waits_for_the_next() {
    let h = hub();
    let (base, hits) = server(200, "", answer("image/jpeg", JPEG)).await;
    h.store.photo_name(PHOTO_OWNER, Some("user_a"), &hex(JPEG)).unwrap();
    let mut events = h.events.subscribe();
    tokio::join!(fetch(&h, &base, false), fetch(&h, &base, false));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(h.store.photo_of_owner("user_a").unwrap().1.data, JPEG);
    assert_eq!(events.try_recv().unwrap(), json!({"type": "resync"}));
    assert!(events.try_recv().is_err(), "one resync for the batch");

    let (base, hits) = server(404, "", b"{}".to_vec()).await;
    h.store.photo_name(PHOTO_OWNER, Some("user_a"), &hex(PNG)).unwrap();
    assert!(h.store.photo_of_owner("user_a").is_none(), "no photo is shown between the old and the new");
    fetch(&h, &base, false).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1, "no retry in a loop");
    assert_eq!(h.store.photo_wanted(), [hex(PNG)], "asked again after a later pull");
}

#[test]
fn a_slow_fetch_brings_back_no_old_or_removed_photo_and_two_people_are_judged_apart() {
    let h = hub();
    let add = |membership: &str, person: &str| {
        h.store
            .add_membership(&crate::store::Membership {
                membership_id: membership.into(),
                user_id: format!("user_{person}"),
                person_id: person.into(),
                invite_id: "inv".into(),
                created_at: 1,
            })
            .unwrap();
    };
    add("mem_a", "ann");
    add("mem_b", "ben");
    let (hash, ids) = (hex(JPEG), |p: &str| vec![p.to_owned()]);
    let photo = || Photo { kind: "image/jpeg".into(), data: JPEG.to_vec() };
    h.store.photo_name("ann", None, &hash).unwrap();
    h.store.photo_name("ann", None, &hex(PNG)).unwrap();
    assert!(!h.store.photo_keep(&hash, &photo()).unwrap(), "the pull named another hash since");
    h.store.photo_name("ann", None, &hash).unwrap();
    h.store.photo_drop("ann").unwrap();
    assert!(!h.store.photo_keep(&hash, &photo()).unwrap(), "removed since");
    h.store.photo_name("gone", None, &hash).unwrap();
    assert!(!h.store.photo_keep(&hash, &photo()).unwrap(), "no longer a person of this computer");

    h.store.photo_name("ann", None, &hash).unwrap();
    h.store.photo_name("ben", None, &hash).unwrap();
    assert!(h.store.photo_keep(&hash, &photo()).unwrap());
    assert!(h.store.photo_drop("ann").unwrap());
    assert!(h.store.photo_of(&ids("ann")).is_none());
    assert_eq!(h.store.photo_of(&ids("ben")).unwrap().data, JPEG, "the same picture, another person's copy");
    h.store.forget_person_rows("ben").unwrap();
    assert!(h.store.photo_of(&ids("ben")).is_none(), "forgotten with the person");
}

#[test]
fn a_pause_takes_the_photo_and_a_pull_read_before_it_puts_nothing_back() {
    let h = hub();
    let member = |membership: &str| crate::store::Membership {
        membership_id: membership.into(),
        user_id: format!("user_{membership}"),
        person_id: "ann".into(),
        invite_id: "inv".into(),
        created_at: 1,
    };
    h.store.add_membership(&member("mem_a")).unwrap();
    let (hash, ids) = (hex(JPEG), vec!["ann".to_owned()]);
    let photo = || Photo { kind: "image/jpeg".into(), data: JPEG.to_vec() };
    let listed = [Listed { membership_id: "mem_a".into(), photo: Some(Some(hash.clone())), ..Default::default() }];
    apply(&h, Some(&listed), None, true);
    assert!(h.store.photo_keep(&hash, &photo()).unwrap());

    h.store.suspend_person("ann").unwrap();
    assert!(h.store.photo_people().is_empty(), "gone with the pause itself");
    apply(&h, Some(&listed), None, true);
    assert!(h.store.photo_people().is_empty(), "a stale pull");
    assert!(!h.store.photo_keep(&hash, &photo()).unwrap());

    // A second, live membership doesn't lift the pause.
    h.store.add_membership(&member("mem_b")).unwrap();
    h.store.photo_name("ann", None, &hash).unwrap();
    assert!(h.store.photo_people().is_empty() && h.store.photo_of(&ids).is_none());

    // A row an earlier build left is neither filled nor kept.
    h.store.exec_for_test(&format!("INSERT INTO person_photos(person, hash) VALUES('ann', '{hash}')"));
    assert!(!h.store.photo_keep(&hash, &photo()).unwrap());
    apply(&h, Some(&listed), None, true);
    assert_eq!(h.store.photo_people(), [] as [String; 0]);
}
