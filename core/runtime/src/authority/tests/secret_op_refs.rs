//! `people.secretSet` with `opRefs` (plan section 7.3): a 1Password reference is recorded as `op:op://...` beside the
//! Keychain references, under the same incarnation, closing and owner rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, rig, set, via};

fn with_op(profile: &str, var: &str, r: &str) -> Value {
    let mut p = set(profile, &[], None);
    p["opRefs"] = json!({ var: r });
    p
}

#[test]
fn an_op_reference_is_recorded_as_op_and_a_repeat_changes_nothing() {
    let mut rig = rig();
    let p = with_op("github/work", "GITHUB_TOKEN", "op://vault/item/field");
    assert_eq!(rig.call("people.secretSet", &p).unwrap()["ok"], true);
    assert_eq!(
        rig.tables()["profiles"]["github/work"]["GITHUB_TOKEN"],
        "op:op://vault/item/field"
    );
    let before = rig.tables();
    rig.call("people.secretSet", &p).unwrap();
    assert_eq!(rig.tables(), before, "the same ref twice is a no-op");
    // a Keychain name beside it, and the op one replaced by a Keychain one
    let mut q = set("github/work", &["GITHUB_ORG"], None);
    q["opRefs"] = json!({"GITHUB_TOKEN": "op://v/i/s/f"});
    rig.call("people.secretSet", &q).unwrap();
    let t = rig.tables()["profiles"]["github/work"].clone();
    assert_eq!(t["GITHUB_TOKEN"], "op:op://v/i/s/f");
    assert_eq!(t["GITHUB_ORG"], "keychain:kith/github/work#GITHUB_ORG");
    rig.call(
        "people.secretSet",
        &set("github/work", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    assert_eq!(
        rig.tables()["profiles"]["github/work"]["GITHUB_TOKEN"],
        "keychain:kith/github/work#GITHUB_TOKEN"
    );
}

#[test]
fn a_bad_op_reference_is_refused_and_never_repeated() {
    let mut rig = rig();
    let long = format!("op://a/b/{}", "c".repeat(520));
    for bad in [
        "op://",
        "op://vault",
        "op://vault/item",
        "op://a//c",
        "op://a/b/c d",
        "op://a/b/c\n",
        "op://a/b/c/d/e",
        "vault/item/field",
        "op:op://a/b/c",
        "--help",
        long.as_str(),
    ] {
        let (why, code) = died(
            &rig.call(
                "people.secretSet",
                &with_op("github/work", "GITHUB_TOKEN", bad),
            )
            .unwrap(),
        );
        assert_eq!(code, 2, "{bad}");
        assert!(why.contains("op reference"), "{why}");
        assert!(
            bad.len() < 8 || !why.contains(bad),
            "the refusal never repeats it: {why}"
        );
    }
    // a name the service does not declare, and one named in both lists
    died(
        &rig.call(
            "people.secretSet",
            &with_op("github/work", "NOPE", "op://a/b/c"),
        )
        .unwrap(),
    );
    let mut both = set("github/work", &["GITHUB_TOKEN"], None);
    both["opRefs"] = json!({"GITHUB_TOKEN": "op://a/b/c"});
    died(&rig.call("people.secretSet", &both).unwrap());
    assert_eq!(
        rig.tables()["profiles"]["github/work"]["GITHUB_TOKEN"],
        "keychain:kith/github/work#GITHUB_TOKEN",
        "nothing was written"
    );
}

#[test]
fn an_op_reference_follows_the_incarnation_rules_and_a_closing_profile_refuses_it() {
    let mut rig = rig();
    let mut p = with_op("github/fresh", "GITHUB_TOKEN", "op://a/b/c");
    p["inc"] = json!("aaaaaaaa11");
    assert_eq!(rig.call("people.secretSet", &p).unwrap()["ok"], true);
    // the profile has an incarnation: an op set without it is refused, and with another one
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &with_op("github/fresh", "GITHUB_TOKEN", "op://a/b/d"),
        )
        .unwrap(),
    );
    assert!(why.contains("has an incarnation"), "{why}");
    p["inc"] = json!("bbbbbbbb22");
    died(&rig.call("people.secretSet", &p).unwrap());
    p["inc"] = json!("aaaaaaaa11");
    p["opRefs"] = json!({"GITHUB_TOKEN": "op://a/b/d"});
    rig.call("people.secretSet", &p).unwrap();
    assert_eq!(
        rig.tables()["profiles"]["github/fresh"]["GITHUB_TOKEN"],
        "op:op://a/b/d"
    );
    rig.call(
        "people.secretClose",
        &via(json!({"profile": "github/fresh"})),
    )
    .unwrap();
    let (why, _) = died(&rig.call("people.secretSet", &p).unwrap());
    assert!(why.contains("being deleted"), "{why}");
}
