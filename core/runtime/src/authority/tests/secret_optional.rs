//! `people.secretSet` for a migrated connector's key that was empty when the keys moved (O5K): the `optional` and
//! `addable` names it takes for `<id>/default` alone (never with a grant), and `existing`, which refuses in the
//! transaction when the account is not there. The model rules are `AccountGrantsO5K` (`set --grant` refuses optional and
//! addable; a key edit never makes the account).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, rig, set, spec};
use super::writes::Rig;

const INC: &str = "a1b2c3d4e5f60718";

fn acme(rig: &mut Rig) {
    // a migrated connector: one required name, one set since (optional), one still empty (addable)
    spec(
        rig,
        "machine",
        "acme",
        &json!({"kind": "connector", "secrets": ["ACME_KEY"], "optional": ["ACME_LATE"], "addable": ["ACME_NEXT"]}),
    );
}

fn with_inc(mut p: Value) -> Value {
    p["inc"] = json!(INC);
    p
}

fn refused(rig: &mut Rig, p: &Value) -> String {
    let (why, _) = died(&rig.call("people.secretSet", p).unwrap());
    why
}

#[test]
fn set_takes_optional_and_addable_names_for_default_without_a_grant_and_nothing_else() {
    let mut rig = rig();
    acme(&mut rig);
    // ok: default, no grant, each kind of name
    for name in ["ACME_KEY", "ACME_LATE", "ACME_NEXT"] {
        let ans = rig
            .call(
                "people.secretSet",
                &with_inc(set("acme/default", &[name], None)),
            )
            .unwrap();
        assert_eq!(ans["ok"], true, "{name}");
    }
    // refused with a grant (a Key card asks for `secrets` and nothing else)
    for name in ["ACME_LATE", "ACME_NEXT"] {
        let why = refused(&mut rig, &set("acme/default", &[name], Some("house")));
        assert!(why.contains("declares; nothing stored"), "{name}: {why}");
    }
    let ok = rig
        .call(
            "people.secretSet",
            &with_inc(set("acme/default", &["ACME_KEY"], Some("house"))),
        )
        .unwrap();
    assert_eq!(ok["ok"], true, "a required name still takes --grant: {ok}");
    // refused for another account of the connector, and for a name the file lists nowhere
    for name in ["ACME_LATE", "ACME_NEXT"] {
        let why = refused(&mut rig, &set("acme/work", &[name], None));
        assert!(why.contains("declares; nothing stored"), "{name}: {why}");
    }
    let why = refused(&mut rig, &set("acme/default", &["OTHER"], None));
    assert!(why.contains("declares; nothing stored"), "{why}");
}

#[test]
fn existing_refuses_in_the_transaction_when_the_account_is_not_there_and_writes_nothing() {
    let mut rig = rig();
    acme(&mut rig);
    let mut p = with_inc(set("acme/default", &["ACME_LATE"], None));
    p["existing"] = json!(true);
    let before = rig.tables();
    let why = refused(&mut rig, &p);
    assert!(why.contains("acme/default is gone"), "{why}");
    assert_eq!(
        rig.tables(),
        before,
        "no account was made, no reference recorded"
    );
    // the account exists: the same call is taken, and a second one for the same account too
    rig.call(
        "people.secretSet",
        &with_inc(set("acme/default", &["ACME_KEY"], None)),
    )
    .unwrap();
    assert_eq!(rig.call("people.secretSet", &p).unwrap()["ok"], true);
    assert_eq!(
        rig.tables()["profiles"]["acme/default"]["ACME_LATE"],
        format!("keychain:kith/acme/default@{INC}#ACME_LATE")
    );
}
