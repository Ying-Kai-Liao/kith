//! `people.secretUnset`: the references of named variables leave a profile (kith-auth's `unset`, the host's Delete of a key
//! on a migrated connector). The refusals are those of `people.secretSet`; a variable or a profile that is not there is a
//! no-op, so a repeat after a lost answer is harmless.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, rig, set, via};

fn unset(profile: &str, vars: &[&str]) -> Value {
    via(json!({"profile": profile, "vars": vars}))
}

#[test]
fn an_unset_drops_the_named_references_only_and_keeps_the_profile_and_its_grants() {
    let mut rig = rig();
    let mut p = set(
        "github/play",
        &["GITHUB_TOKEN", "GITHUB_ORG"],
        Some("house"),
    );
    p["opRefs"] = json!({});
    rig.call("people.secretSet", &p).unwrap();
    let ans = rig
        .call(
            "people.secretUnset",
            &unset("github/play", &["GITHUB_TOKEN"]),
        )
        .unwrap();
    assert_eq!(ans["ok"], true);
    assert_eq!(ans["removed"], json!(["GITHUB_TOKEN"]));
    let t = rig.tables();
    assert_eq!(
        t["profiles"]["github/play"],
        json!({"GITHUB_ORG": "keychain:kith/github/play#GITHUB_ORG"})
    );
    assert!(
        t["grants"]["house"]["github"]
            .to_string()
            .contains("github/play"),
        "the grant stays"
    );
    // the last one too: the (now empty) profile stays for the grant that names it
    rig.call("people.secretUnset", &unset("github/play", &["GITHUB_ORG"]))
        .unwrap();
    assert_eq!(rig.tables()["profiles"]["github/play"], json!({}));
}

#[test]
fn an_op_reference_is_dropped_the_same_way() {
    let mut rig = rig();
    let mut p = set("github/play", &[], None);
    p["opRefs"] = json!({"GITHUB_TOKEN": "op://vault/item/field"});
    rig.call("people.secretSet", &p).unwrap();
    let ans = rig
        .call(
            "people.secretUnset",
            &unset("github/play", &["GITHUB_TOKEN"]),
        )
        .unwrap();
    assert_eq!(ans["removed"], json!(["GITHUB_TOKEN"]));
    assert_eq!(rig.tables()["profiles"]["github/play"], json!({}));
}

#[test]
fn a_repeat_a_missing_variable_and_a_missing_profile_change_nothing_and_succeed() {
    let mut rig = rig();
    rig.call(
        "people.secretSet",
        &set("github/play", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    rig.call(
        "people.secretUnset",
        &unset("github/play", &["GITHUB_TOKEN"]),
    )
    .unwrap();
    let before = rig.tables();
    for (profile, var) in [
        ("github/play", "GITHUB_TOKEN"),
        ("github/play", "GITHUB_ORG"),
        ("github/nope", "GITHUB_TOKEN"),
    ] {
        let ans = rig
            .call("people.secretUnset", &unset(profile, &[var]))
            .unwrap();
        assert_eq!(ans["ok"], true, "{profile} {var}");
        assert_eq!(ans["removed"], json!([]));
    }
    assert_eq!(rig.tables(), before);
}

#[test]
fn a_bad_name_a_bad_profile_and_an_empty_list_are_refused_with_no_value_and_no_write() {
    let mut rig = rig();
    rig.call(
        "people.secretSet",
        &set("github/play", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    let before = rig.tables();
    for (p, why) in [
        (
            unset("github/play", &["GITHUB_TOKEN", "bad name"]),
            "not a variable name",
        ),
        (unset("github/play", &[]), "at least one variable"),
        (unset("github", &["GITHUB_TOKEN"]), "<service>/<account>"),
        (unset("nosuch/play", &["X"]), "no service"),
    ] {
        let (msg, code) = died(&rig.call("people.secretUnset", &p).unwrap());
        assert!(msg.contains(why), "{p}: {msg}");
        assert!(code == 1 || code == 2);
        assert!(
            !msg.contains("bad name"),
            "the refusal never repeats a name: {msg}"
        );
    }
    assert_eq!(
        rig.tables(),
        before,
        "a refusal changes nothing, not even the good name beside it"
    );
}

#[test]
fn only_the_owner_and_only_through_the_switch() {
    let mut rig = rig();
    rig.call(
        "people.secretSet",
        &set("github/play", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    let before = rig.tables();
    // a guest's MCP server runs outside the box with its own KITH_PERSON
    rig.c.person = Some("sam".to_owned());
    let ans = rig
        .call(
            "people.secretUnset",
            &unset("github/play", &["GITHUB_TOKEN"]),
        )
        .unwrap();
    assert_eq!(
        died(&ans),
        ("refused: not available to this run".to_owned(), 2)
    );
    assert_eq!(rig.tables(), before);
    rig.c.person = None;
    // without `viaSwitch` the method is not served at all
    let e = rig
        .call(
            "people.secretUnset",
            &json!({"profile": "github/play", "vars": ["GITHUB_TOKEN"]}),
        )
        .unwrap_err();
    assert!(e.contains("needs viaSwitch"), "{e}");
    assert_eq!(rig.tables(), before);
}

#[test]
fn a_profile_or_connector_being_deleted_is_refused_and_so_is_another_incarnation() {
    let mut rig = rig();
    let mut p = set("github/fresh", &["GITHUB_TOKEN"], None);
    p["inc"] = json!("aaaaaaaa11");
    rig.call("people.secretSet", &p).unwrap();
    // the profile has an incarnation: an unset must send it, and the same one
    let (why, _) = died(
        &rig.call(
            "people.secretUnset",
            &unset("github/fresh", &["GITHUB_TOKEN"]),
        )
        .unwrap(),
    );
    assert!(why.contains("has an incarnation"), "{why}");
    let mut other = unset("github/fresh", &["GITHUB_TOKEN"]);
    other["inc"] = json!("bbbbbbbb22");
    let (why, _) = died(&rig.call("people.secretUnset", &other).unwrap());
    assert!(why.contains("re-made"), "{why}");
    let before = rig.tables();
    assert_eq!(
        before["profiles"]["github/fresh"]["GITHUB_TOKEN"],
        "keychain:kith/github/fresh@aaaaaaaa11#GITHUB_TOKEN"
    );
    // while the account is being deleted, nothing is taken out of it behind the delete's back
    rig.call(
        "people.secretClose",
        &via(json!({"profile": "github/fresh"})),
    )
    .unwrap();
    let mut same = unset("github/fresh", &["GITHUB_TOKEN"]);
    same["inc"] = json!("aaaaaaaa11");
    let (why, _) = died(&rig.call("people.secretUnset", &same).unwrap());
    assert!(why.contains("being deleted"), "{why}");
    // the right incarnation, on a profile that is not closing, takes it out
    let mut rig = super::secret_writes::rig();
    rig.call("people.secretSet", &p).unwrap();
    assert_eq!(
        rig.call("people.secretUnset", &same).unwrap()["removed"],
        json!(["GITHUB_TOKEN"])
    );
    // a connector being removed refuses it too
    rig.call("people.secretSet", &p).unwrap();
    rig.call("people.secretClose", &via(json!({"service": "github"})))
        .unwrap();
    let (why, _) = died(&rig.call("people.secretUnset", &same).unwrap());
    assert!(why.contains("being removed"), "{why}");
}

#[test]
fn a_name_the_service_no_longer_declares_is_taken_out() {
    // the host's Delete clears the vault first, which drops the name from the service file's `secrets`
    let mut rig = rig();
    rig.call(
        "people.secretSet",
        &set("github/play", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    super::secret_writes::spec(&rig, "kernel", "github", &json!({"secrets": []}));
    let ans = rig
        .call(
            "people.secretUnset",
            &unset("github/play", &["GITHUB_TOKEN"]),
        )
        .unwrap();
    assert_eq!(ans["removed"], json!(["GITHUB_TOKEN"]));
    // a name that was never declared is a no-op, not a refusal
    let ans = rig
        .call(
            "people.secretUnset",
            &unset("github/play", &["NOT_DECLARED"]),
        )
        .unwrap();
    assert_eq!(ans["ok"], true);
    assert_eq!(ans["removed"], json!([]));
}
