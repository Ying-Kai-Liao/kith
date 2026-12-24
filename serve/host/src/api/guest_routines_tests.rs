//! The owner's routines switch through the router (`api/guest_routines.rs`), against the real kith-auth, the real
//! migration step and a real core daemon: who is listed, what is counted, who may call. The switch's own rules and a
//! person's jobs are the core's tests (`schedules/person_tests.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::authority::{CoreDown, CoreRefused};
use super::devices::{Caller, Forbidden, NotAllowed};
use super::guest_routines::not_turned;
use super::rig::Rig;
use super::roles;
use super::{dispatch, error_status};
use crate::store::{Device, DeviceSource};
use serde_json::{Value, json};

async fn owner(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// A write to the core's tables, as its own routed writes are made.
fn write(core: &Core, method: &str, mut params: Value) {
    params["viaSwitch"] = true.into();
    core.ask(method, params).unwrap_or_else(|| panic!("{method}"));
}

fn share(core: &Core, person: &str, agent: &str) {
    write(core, "people.grant", json!({"person": person, "agent": agent, "preset": "member"}));
}

fn put(core: &Core, person: Option<&str>, agent: &str, id: &str) {
    let mut p = json!({"agent": agent, "id": id, "task": "SECRET-TASK", "cron": "0 8 * * *"});
    if let Some(who) = person {
        p["caller"] = json!({"person": who});
    }
    daemon(core, "schedule.put", &p);
}

/// A `schedule.*` row, which takes no view of the caller's (`Core::ask` adds one).
fn daemon(core: &Core, method: &str, params: &Value) {
    crate::core_front::ask(&core.data().folders, method, params).unwrap_or_else(|| panic!("{method}"));
}

/// Sam has `house` and `money`, on a core that holds authority.
fn start(r: &Rig) -> Core {
    let core = Core::start_stepped(r);
    write(&core, "people.addPerson", json!({"id": "sam"}));
    share(&core, "sam", "house");
    share(&core, "sam", "money");
    core
}

async fn read(r: &Rig, b: Value) -> Vec<Value> {
    owner(r, "guestRoutines", b).await.unwrap()["shares"].as_array().unwrap().clone()
}

async fn set(r: &Rig, agent: &str, person: &str, on: bool) -> anyhow::Result<Value> {
    owner(r, "setGuestRoutines", json!({"agent": agent, "person": person, "on": on})).await
}

fn row(agent: &str, person: &str, on: bool, kept: u64) -> Value {
    json!({"agent": agent, "person": person, "on": on, "kept": kept})
}

#[tokio::test]
async fn a_share_reads_off_until_set_and_keeps_its_routines_while_off() {
    let r = Rig::new().await;
    let core = start(&r);
    assert_eq!(read(&r, json!({"agent": "house"})).await, [row("house", "sam", false, 0)]);

    let on = set(&r, "house", "sam", true).await.unwrap();
    assert_eq!(on, row("house", "sam", true, 0));
    assert_eq!(set(&r, "house", "sam", true).await.unwrap(), on, "on twice");
    put(&core, Some("sam"), "house", "tea");
    put(&core, Some("sam"), "house", "walk");
    daemon(
        &core,
        "schedule.setPaused",
        &json!({"agent": "house", "id": "walk", "paused": true, "caller": {"person": "sam"}}),
    );
    // the owner's own job for them has no share number and is not counted
    put(&core, None, "house", "owners");

    let off = set(&r, "house", "sam", false).await.unwrap();
    assert_eq!(off, row("house", "sam", false, 2), "paused and stopped ones are kept");
    assert_eq!(set(&r, "house", "sam", false).await.unwrap(), off, "off twice");
    let seen = read(&r, json!({"person": "sam"})).await;
    assert_eq!(seen, [row("house", "sam", false, 2), row("money", "sam", false, 0)]);
    assert!(!json!(seen).to_string().contains("SECRET"), "a number only");

    // shared again: a new share, off, with none of the old ones
    write(&core, "people.revoke", json!({"person": "sam", "agent": "house"}));
    assert!(read(&r, json!({"agent": "house"})).await.is_empty(), "unshared is not listed");
    share(&core, "sam", "house");
    assert_eq!(read(&r, json!({"agent": "house"})).await, [row("house", "sam", false, 0)]);
}

#[tokio::test]
async fn only_a_persons_own_share_is_listed_or_set() {
    let r = Rig::new().await;
    let core = start(&r);
    write(&core, "people.addPerson", json!({"id": "pat"}));
    share(&core, "pat", "house");
    write(&core, "people.addBot", json!({"id": "helper", "of": "sam"}));
    write(&core, "people.grant", json!({"person": "helper", "agent": "house", "preset": "guest"}));
    write(&core, "people.suspend", json!({"id": "pat"}));

    assert_eq!(read(&r, json!({"agent": "house"})).await, [row("house", "sam", false, 0)]);
    for who in ["pat", "helper", "kai", "*", "nobody"] {
        let e = set(&r, "house", who, true).await.unwrap_err().to_string();
        assert_eq!(e, "house isn't shared with them.", "{who}");
        assert!(read(&r, json!({"person": who})).await.is_empty(), "{who}");
    }
    let e = set(&r, "nowhere", "sam", true).await.unwrap_err().to_string();
    assert_eq!(e, "nowhere isn't shared with them.");

    // a renamed person is found under either id, and listed under the present one
    write(&core, "people.renamePerson", json!({"id": "sam", "to": "ben"}));
    assert_eq!(set(&r, "house", "sam", true).await.unwrap(), row("house", "ben", true, 0));
    assert_eq!(read(&r, json!({"agent": "house", "person": "sam"})).await, [row("house", "ben", true, 0)]);
}

#[tokio::test]
async fn a_count_that_cannot_be_read_is_left_out_and_never_zero() {
    let r = Rig::new().await;
    let core = start(&r);
    let jobs = core.data().folders.state.join("agents/house");
    std::fs::create_dir_all(&jobs).unwrap();
    std::fs::write(jobs.join("jobs.json"), "not json").unwrap();
    let unknown = json!({"agent": "house", "person": "sam", "on": false});
    assert_eq!(read(&r, json!({})).await, [unknown, row("money", "sam", false, 0)]);
    // the change is made all the same
    let said = set(&r, "house", "sam", true).await.unwrap();
    assert_eq!(said, json!({"agent": "house", "person": "sam", "on": true}));
}

#[tokio::test]
async fn without_a_core_that_has_the_switch_the_read_is_refused() {
    let r = Rig::new().await;
    // authority not switched: auth.json is still the truth, and it has no switch
    let core = Core::start(&r);
    core.on();
    for b in [json!({}), json!({"agent": "house", "person": "nobody"})] {
        assert!(owner(&r, "guestRoutines", b).await.is_err());
    }
    drop(core);
    // no core at all
    let mut gone = Core::start_stepped(&r);
    gone.stop();
    assert!(owner(&r, "guestRoutines", json!({})).await.is_err());
}

#[tokio::test]
async fn the_switch_is_the_owners_alone() {
    let r = Rig::new().await;
    let _core = start(&r);
    let member = r.device("sam-phone", Some("sam"));
    let guest = r.unproven_device("sam-new", Some("sam"));
    let bot = r.device("bot-key", None);
    // the same key as a bot guest's, which is never the owner's whatever else it is
    let store = &r.hub.store;
    let d = store.device("bot-key").unwrap();
    store.put_device(&Device { source: DeviceSource::Bot, ..d }).unwrap();
    for m in ["guestRoutines", "setGuestRoutines"] {
        assert!(!roles::member_may(m) && !roles::bot_may(m), "{m} is the owner's");
        assert!(!roles::UNPROVEN_METHODS.contains(&m) && !roles::BOT_PENDING_METHODS.contains(&m), "{m}");
        for caller in [&member, &guest, &bot] {
            let e =
                dispatch(&r.hub, caller, m, json!({"agent": "house", "person": "sam", "on": true})).await.unwrap_err();
            assert!(e.is::<NotAllowed>() || e.is::<Forbidden>(), "{m}: {e:#}");
        }
    }
    assert_eq!(read(&r, json!({"agent": "house"})).await, [row("house", "sam", false, 0)], "nothing changed");
}

#[test]
fn a_refusal_of_the_core_is_said_by_the_way_the_switch_was_going() {
    for (on, sentence) in [
        (true, "Couldn't turn this on. Try again."),
        (false, "Couldn't turn this off. The routines are still on. Try again."),
    ] {
        let refused = anyhow::Error::new(CoreRefused("house is not shared with sam".to_owned()));
        let e = not_turned(refused, on);
        assert_eq!(e.to_string(), sentence);
        let (_, sent) = error_status(&e);
        assert_eq!(sent, sentence, "the core's words stay here");
    }
    // a lost connection may have made the change: it never claims the routines are still on
    let down = not_turned(anyhow::Error::new(CoreDown("gone; it may have run".to_owned())), false);
    assert!(down.is::<CoreDown>() && !down.to_string().contains("still on"));
}
