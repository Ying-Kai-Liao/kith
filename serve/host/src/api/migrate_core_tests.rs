//! O5b against a real core daemon (the one the host tests start, `access_core_tests::Core`): the re-point as the driver sends
//! it, through the core's own strict door, which a stand-in cannot check. Design host test (a)/(d): the grants move to the
//! account the values went to, and a re-made account is refused with the core's words, not a malformed call.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::rig::Rig;
use crate::market::migrate::{AuthPorts, Ports};
use serde_json::{Value, json};

const INC: &str = "a1b2c3d4e5f60718";

fn via(mut p: Value) -> Value {
    p["viaSwitch"] = true.into();
    p["dies"] = true.into();
    p
}

#[cfg(unix)]
#[tokio::test]
async fn the_core_takes_the_repoint_the_driver_sends_and_refuses_a_remade_account_in_its_own_words() {
    let r = Rig::new().await;
    let core = Core::start(&r);
    core.switched();
    // The connector as the mirror writes it before the migration: no `secrets`, the names a copy will take.
    let services = core.data().kernel.join("services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(services.join("acme.json"), json!({"kind": "connector", "migrating": ["ACME_KEY"]}).to_string())
        .unwrap();
    core.on();
    let granted = core
        .ask(
            "people.secretGrant",
            via(json!({"agents": ["house", "house@sam"], "service": "acme", "profiles": ["acme/host"]})),
        )
        .expect("the grant");
    assert!(granted.get("died").is_none(), "{granted}");
    let set = core
        .ask("people.secretSet", via(json!({"profile": "acme/default", "vars": ["ACME_KEY"], "inc": INC})))
        .expect("the set");
    assert!(set.get("died").is_none(), "{set}");
    // The core reads the incarnation the driver reads.
    let view = AuthPorts.view().await.unwrap();
    assert_eq!(view["profile_incs"]["acme/default"], INC);
    // Another incarnation: refused by the rules (not a params error).
    let said = AuthPorts.repoint("acme", "ffffffffffffffff").await.unwrap_err().to_string();
    assert!(said.contains("re-made"), "{said}");
    AuthPorts.repoint("acme", INC).await.expect("the re-point goes through the core's door");
    let view = AuthPorts.view().await.unwrap();
    assert_eq!(view["grants"]["house"]["acme"], "acme/default");
    assert_eq!(view["grants"]["house@sam"]["acme"], "acme/default");
    // Again: nothing more to move, and no error (a driver that crashed resumes here).
    AuthPorts.repoint("acme", INC).await.expect("a second re-point is a no-op");
}
