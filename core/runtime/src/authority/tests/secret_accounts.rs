//! Connector accounts in the core (plan section 7, O2a): the grant row's revision (`ifRev`), the person check in the
//! grant's own transaction, the delete marks and the incarnation of a profile. Each test names the `AccountGrants` model
//! step it holds (`model/AccountGrants.tla`, results.md).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, grant, rig, set, via};
use super::writes::Rig;

fn with_inc(profile: &str, inc: &str) -> Value {
    let mut p = set(profile, &["GITHUB_TOKEN"], None);
    p["inc"] = json!(inc);
    p
}

fn rev(rig: &mut Rig, agent: &str, service: &str) -> u64 {
    rig.tables()["grant_revs"][agent][service]
        .as_u64()
        .unwrap_or(0)
}

fn revoke(rig: &mut Rig, agent: &str, service: &str) -> Value {
    rig.call(
        "people.secretRevoke",
        &via(json!({"agent": agent, "service": service})),
    )
    .unwrap()
}

fn close(rig: &mut Rig, target: &str, name: &str) -> Value {
    rig.call("people.secretClose", &via(json!({ target: name })))
        .unwrap()
}

fn drop_it(rig: &mut Rig, params: Value) -> Value {
    rig.call("people.secretDrop", &via(params)).unwrap()
}

#[test]
fn a_stale_connect_is_refused_after_a_disconnect_and_a_reconnect_to_the_same_value() {
    // model: A2Cut (nofix_rev fails in 6 steps): the value is the same again, the revision is not
    let mut rig = rig();
    // a row from before revisions has none: it reads as 0 and still takes a grant
    assert_eq!(rev(&mut rig, "house", "github"), 0);
    revoke(&mut rig, "house", "github");
    assert_eq!(rev(&mut rig, "house", "github"), 1, "a disconnect moves it");
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/work"]),
    )
    .unwrap();
    assert_eq!(rev(&mut rig, "house", "github"), 2);

    // the connect that read the row at revision 0 (before the disconnect)
    let before = rig.tables();
    let mut stale = grant(&["house"], "github", &["github/work"]);
    stale["ifRev"] = json!({"house": 0});
    let (why, _) = died(&rig.call("people.secretGrant", &stale).unwrap());
    assert!(why.contains("grant changed while this ran"), "{why}");
    assert_eq!(rig.tables(), before, "a refusal writes nothing");
    // the value is what that caller saw: the old check would have let it through
    let mut by_value = grant(&["house"], "github", &["github/work"]);
    by_value["ifHave"] = json!({"house": ["github/work"]});
    assert_eq!(
        rig.call("people.secretGrant", &by_value).unwrap()["ok"],
        true,
        "ifHave still works for an old caller"
    );

    // a caller that reads the revision from the view sends the current one
    let seen = rig.call("people.secretsView", &json!({})).unwrap()["auth"]["grant_revs"]["house"]
        ["github"]
        .as_u64()
        .unwrap();
    let mut fresh = grant(&["house"], "github", &["github/work"]);
    fresh["ifRev"] = json!({ "house": seen });
    assert_eq!(rig.call("people.secretGrant", &fresh).unwrap()["ok"], true);

    // a bad shape is the request's fault, not a stale read
    let mut bad = grant(&["house"], "github", &["github/work"]);
    bad["ifRev"] = json!({"house": "two"});
    let (why, code) = died(&rig.call("people.secretGrant", &bad).unwrap());
    assert!(why.contains("ifRev takes a revision number"), "{why}");
    assert_eq!(code, 2);
}

#[test]
fn a_revoke_of_one_grant_checks_the_revision_too_and_a_delete_keeps_it_moving() {
    let mut rig = rig();
    let one = |if_rev: u64| {
        via(
            json!({"agent": "house", "service": "github", "profile": "github/work", "ifRev": if_rev}),
        )
    };
    let (why, _) = died(&rig.call("people.secretRevoke", &one(5)).unwrap());
    assert!(why.contains("grant changed while this ran"), "{why}");
    assert_eq!(
        rig.call("people.secretRevoke", &one(0)).unwrap()["ok"],
        true
    );
    assert_eq!(rev(&mut rig, "house", "github"), 1);
    // the row is gone, and its revision is not: a later grant lands on 2, never back on 0
    assert!(rig.tables()["grants"].get("house").is_none());
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/work"]),
    )
    .unwrap();
    assert_eq!(rev(&mut rig, "house", "github"), 2);
    // a write that changes nothing does not move it
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/work"]),
    )
    .unwrap();
    assert_eq!(rev(&mut rig, "house", "github"), 2);
}

#[test]
fn a_grant_for_a_revoked_person_is_refused_in_the_same_transaction() {
    // model: rev (b), 8 steps: a revoke that found no row to cut left nothing for a stale connect to see
    let mut rig = rig();
    let before = rig.tables();
    // pat is revoked in the world; there was never a row for them
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["house@pat"], "github", &["github/work"]),
        )
        .unwrap(),
    );
    assert!(why.contains("pat is revoked or suspended"), "{why}");
    assert_eq!(rig.tables(), before);
    // the same call even with the revision it would have matched
    let mut p = grant(&["house@pat"], "github", &["github/work"]);
    p["ifRev"] = json!({"house@pat": 0});
    assert!(
        died(&rig.call("people.secretGrant", &p).unwrap())
            .0
            .contains("revoked or suspended")
    );
    // a person in good standing still gets theirs, and a suspended one stops getting more
    rig.call(
        "people.secretGrant",
        &grant(&["house@sam"], "github", &["github/work"]),
    )
    .unwrap();
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["house@sam"], "github", &["github/play"]),
        )
        .unwrap(),
    );
    assert!(why.contains("sam is revoked or suspended"), "{why}");
}

#[test]
fn nothing_is_granted_or_set_on_an_account_that_is_closing() {
    // model: live (nofix_live fails A4 in 5 steps)
    let mut rig = rig();
    let ans = close(&mut rig, "profile", "github/work");
    assert_eq!(ans["ok"], true);
    assert_eq!(ans["inc"], "0", "a profile from before incarnations is 0");
    let t = rig.tables();
    assert!(
        t["grants"].get("house").is_none(),
        "the mark and the grants go in one step: {t}"
    );
    assert_eq!(t["closing_profiles"]["github/work"], "0");
    assert_eq!(rev(&mut rig, "house", "github"), 1);

    let before = rig.tables();
    for p in [
        grant(&["house"], "github", &["github/work"]),
        grant(&["house@sam"], "github", &["github/work"]),
        set("github/work", &["GITHUB_ORG"], None),
        set("github/work", &["GITHUB_TOKEN"], Some("house")),
    ] {
        let m = if p.get("agents").is_some() {
            "people.secretGrant"
        } else {
            "people.secretSet"
        };
        let (why, _) = died(&rig.call(m, &p).unwrap());
        assert!(why.contains("github/work is being deleted"), "{p}: {why}");
    }
    assert_eq!(rig.tables(), before, "a refusal writes nothing");

    // another account of the connector is not marked
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/other"]),
    )
    .unwrap();

    // asking again for what is marked changes nothing and answers the same
    let again = rig.tables();
    assert_eq!(close(&mut rig, "profile", "github/work")["inc"], "0");
    assert_eq!(rig.tables(), again);
}

#[test]
fn a_delete_steps_only_while_its_mark_and_incarnation_hold_and_a_remade_account_starts_clean() {
    // model: live (DStep) and A5 (a re-made account starts with no agents)
    let mut rig = rig();
    // a drop with no mark is refused and drops nothing
    let (why, _) = died(&drop_it(&mut rig, json!({"profile": "github/work"})));
    assert!(why.contains("not being deleted"), "{why}");
    assert!(rig.tables()["profiles"].get("github/work").is_some());

    close(&mut rig, "profile", "github/work");
    // another incarnation than the one marked
    let (why, _) = died(&drop_it(
        &mut rig,
        json!({"profile": "github/work", "inc": "deadbeef00"}),
    ));
    assert!(why.contains("re-made since it was marked"), "{why}");
    assert!(rig.tables()["profiles"].get("github/work").is_some());

    assert_eq!(
        drop_it(&mut rig, json!({"profile": "github/work", "inc": "0"}))["ok"],
        true
    );
    let t = rig.tables();
    assert!(t["profiles"].get("github/work").is_none());
    assert!(t.get("closing_profiles").is_none(), "the mark goes with it");
    // a retry after it finished says so: the mark is gone
    let (why, _) = died(&drop_it(&mut rig, json!({"profile": "github/work"})));
    assert!(why.contains("not being deleted"), "{why}");
    let (why, _) = died(
        &rig.call(
            "people.secretClose",
            &via(json!({"profile": "github/work"})),
        )
        .unwrap(),
    );
    assert!(why.contains("no profile 'github/work'"), "{why}");

    // the name made again is a new incarnation with no mark and no grants
    let made = rig
        .call("people.secretSet", &with_inc("github/work", "aaaaaaaa11"))
        .unwrap();
    let inc = made["inc"].as_str().unwrap().to_owned();
    assert!(inc != "0", "{inc}");
    assert_eq!(
        rig.tables()["profiles"]["github/work"]["GITHUB_TOKEN"],
        "keychain:kith/github/work@aaaaaaaa11#GITHUB_TOKEN",
        "the reference names the incarnation the Keychain item was written for"
    );
    let t = rig.tables();
    assert_eq!(t["profile_incs"]["github/work"], inc.as_str());
    assert!(t.get("closing_profiles").is_none());
    assert!(
        t["grants"].get("house").is_none(),
        "no one holds the re-made account: {t}"
    );
    // and it takes a grant again
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/work"]),
    )
    .unwrap();
}

#[test]
fn removing_a_connector_marks_every_account_drops_every_grant_and_reopens_only_when_they_are_gone()
{
    // model: R1 (grants and marks in one step), R2, and the reinstall that clears the mark
    let mut rig = rig();
    rig.call(
        "people.secretGrant",
        &grant(&["house@sam"], "github", &["github/work"]),
    )
    .unwrap();
    let ans = close(&mut rig, "service", "github");
    assert_eq!(
        ans["accounts"],
        json!([{"profile": "github/work", "inc": "0"}])
    );
    let t = rig.tables();
    assert!(
        t["grants"].get("house").is_none() && t["grants"].get("house@sam").is_none(),
        "{t}"
    );
    assert_eq!(t["closing_services"]["github"], true);

    // no account is added, no grant made, while the connector is closing
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &set("github/new", &["GITHUB_TOKEN"], None),
        )
        .unwrap(),
    );
    assert!(why.contains("github is being removed"), "{why}");
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["house"], "github", &["github/work"]),
        )
        .unwrap(),
    );
    assert!(why.contains("github is being removed"), "{why}");
    // another connector is not touched
    rig.call(
        "people.secretSet",
        &set("slack/new", &["SLACK_TOKEN"], None),
    )
    .unwrap();

    // the order mark, drop, reopen cannot be skipped
    let (why, _) = died(
        &rig.call("people.secretReopen", &via(json!({"service": "github"})))
            .unwrap(),
    );
    assert!(why.contains("github/work is still there"), "{why}");
    assert_eq!(drop_it(&mut rig, json!({"service": "github"}))["ok"], true);
    let t = rig.tables();
    assert!(t["profiles"].get("github/work").is_none());
    assert!(t["profiles"].get("slack/new").is_some());
    assert!(t.get("closing_profiles").is_none());
    assert_eq!(
        t["closing_services"]["github"], true,
        "the connector's mark outlives its accounts until the reinstall"
    );
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &set("github/new", &["GITHUB_TOKEN"], None),
        )
        .unwrap(),
    );
    assert!(why.contains("github is being removed"), "{why}");
    assert_eq!(
        rig.call("people.secretReopen", &via(json!({"service": "github"})))
            .unwrap()["ok"],
        true
    );
    assert!(rig.tables().get("closing_services").is_none());
    rig.call(
        "people.secretSet",
        &set("github/new", &["GITHUB_TOKEN"], None),
    )
    .unwrap();
    // a drop with no mark holds nothing
    let (why, _) = died(&drop_it(&mut rig, json!({"service": "github"})));
    assert!(why.contains("not being removed"), "{why}");
}

#[test]
fn a_set_names_the_incarnation_it_wrote_values_for() {
    // model: incRefs (nofix_incRefs_cli fails A1 in 15 steps): refs name one incarnation
    let mut rig = rig();
    let named = |profile: &str, inc: &str| {
        let mut p = set(profile, &["GITHUB_TOKEN"], None);
        p["inc"] = json!(inc);
        p
    };
    let made = rig
        .call(
            "people.secretSet",
            &named("github/fresh", "0123456789abcdef"),
        )
        .unwrap();
    assert_eq!(made["inc"], "0123456789abcdef");
    // the same incarnation again is a rotation
    rig.call(
        "people.secretSet",
        &named("github/fresh", "0123456789abcdef"),
    )
    .unwrap();
    // values written for another one are not recorded on this
    let before = rig.tables();
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &named("github/fresh", "fedcba9876543210"),
        )
        .unwrap(),
    );
    assert!(why.contains("was re-made since these values"), "{why}");
    assert_eq!(rig.tables(), before);
    // an old profile is incarnation 0 and takes values written for 0
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &named("github/work", "0123456789abcdef"),
        )
        .unwrap(),
    );
    assert!(why.contains("was re-made"), "{why}");
    // a new profile's incarnation is hex of a fixed length, so it never collides with a minted `c<N>`
    let (why, _) = died(
        &rig.call("people.secretSet", &named("github/x", "c1"))
            .unwrap(),
    );
    assert!(why.contains("8 to 64 lowercase hex"), "{why}");
}

#[test]
fn the_view_and_the_digest_carry_the_new_tables_only_once_they_have_rows() {
    let mut rig = rig();
    let digest = |rig: &mut Rig| rig.call("people.revision", &json!({})).unwrap()["digest"].clone();
    let view = rig.call("people.secretsView", &json!({})).unwrap();
    for k in [
        "grant_revs",
        "profile_incs",
        "closing_profiles",
        "closing_services",
    ] {
        assert!(view["auth"].get(k).is_none(), "{k} is left out while empty");
    }
    let d0 = digest(&mut rig);
    close(&mut rig, "profile", "github/work");
    let view = rig.call("people.secretsView", &json!({})).unwrap();
    assert_eq!(view["auth"]["closing_profiles"]["github/work"], "0");
    assert_eq!(view["auth"]["grant_revs"]["house"]["github"], 1);
    assert_ne!(digest(&mut rig), d0, "a mark or a revision is a change");
}

#[test]
fn a_stale_connect_does_not_make_a_dropped_account_again() {
    // model: C2 under `live` needs the account to exist (nofix_live fails A4)
    let mut rig = rig();
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/other"]),
    )
    .unwrap();
    close(&mut rig, "profile", "github/other");
    drop_it(&mut rig, json!({"profile": "github/other"}));
    let before = rig.tables();
    let mut stale = grant(&["house"], "github", &["github/other"]);
    stale["ifRev"] = json!({"house": rev(&mut rig, "house", "github")});
    let (why, _) = died(&rig.call("people.secretGrant", &stale).unwrap());
    assert!(why.contains("github/other does not exist"), "{why}");
    assert_eq!(rig.tables(), before);
    // a connector's host profile is the one a checked write may make
    let mut host = grant(&["house"], "github", &["github/host"]);
    host["ifRev"] = json!({"house": rev(&mut rig, "house", "github")});
    assert_eq!(rig.call("people.secretGrant", &host).unwrap()["ok"], true);
    assert!(rig.tables()["profile_incs"]["github/host"].is_string());
}

#[test]
fn an_if_have_connect_makes_no_account_either() {
    let mut rig = rig();
    let before = rig.tables();
    let mut p = grant(&["house"], "github", &["github/nowhere"]);
    p["ifHave"] = json!({"house": []});
    let (why, _) = died(&rig.call("people.secretGrant", &p).unwrap());
    assert!(why.contains("github/nowhere does not exist"), "{why}");
    assert_eq!(rig.tables(), before);
    // the host profile of a connector is still made by it, and a plain grant (no check) still makes one
    let mut host = grant(&["house"], "github", &["github/host"]);
    host["ifHave"] = json!({"house": ["github/work"]});
    assert_eq!(rig.call("people.secretGrant", &host).unwrap()["ok"], true);
    let plain = grant(&["bridge"], "github", &["github/made"]);
    assert_eq!(rig.call("people.secretGrant", &plain).unwrap()["ok"], true);
}

#[test]
fn an_if_rev_names_every_agent_written() {
    let mut rig = rig();
    let mut p = grant(&["house", "bridge"], "github", &["github/work"]);
    p["ifRev"] = json!({"house": 0});
    let (why, code) = died(&rig.call("people.secretGrant", &p).unwrap());
    assert!(why.contains("ifRev must name every agent written"), "{why}");
    assert_eq!(code, 2);
}

#[test]
fn an_incarnation_is_never_given_twice() {
    let mut rig = rig();
    rig.call("people.secretSet", &with_inc("github/a", "aaaaaaaa11"))
        .unwrap();
    // a values write that names no incarnation is refused for a profile that has one
    let (why, _) = died(
        &rig.call(
            "people.secretSet",
            &set("github/a", &["GITHUB_TOKEN"], None),
        )
        .unwrap(),
    );
    assert!(why.contains("has an incarnation"), "{why}");
    close(&mut rig, "profile", "github/a");
    drop_it(&mut rig, json!({"profile": "github/a"}));
    // the name made again may not take the one it had
    let e = rig
        .call("people.secretSet", &with_inc("github/a", "aaaaaaaa11"))
        .unwrap_err();
    assert!(e.contains("was used before"), "{e}");
    let again = rig
        .call("people.secretSet", &with_inc("github/a", "bbbbbbbb22"))
        .unwrap();
    assert_eq!(again["inc"], "bbbbbbbb22");
}

#[test]
fn a_replayed_connector_close_after_a_reinstall_is_fenced_by_the_accounts_it_looked_at() {
    let mut rig = rig();
    let looked = json!({"github/work": "0"});
    // a close that names other accounts than the connector has now marks nothing
    let before = rig.tables();
    let (why, _) = died(
        &rig.call(
            "people.secretClose",
            &via(json!({"service": "github", "accounts": {"github/old": "0"}})),
        )
        .unwrap(),
    );
    assert!(why.contains("changed since you looked"), "{why}");
    assert_eq!(rig.tables(), before);
    // the accounts it did look at: marks and drops
    let ans = rig
        .call(
            "people.secretClose",
            &via(json!({"service": "github", "accounts": looked})),
        )
        .unwrap();
    assert_eq!(ans["ok"], true);
}

#[test]
fn removing_a_person_or_renaming_one_moves_the_revisions_of_their_grant_rows() {
    let mut rig = rig();
    rig.call(
        "people.secretGrant",
        &grant(&["house@sam"], "github", &["github/work"]),
    )
    .unwrap();
    assert_eq!(rev(&mut rig, "house@sam", "github"), 1);
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "samuel"}))
        .unwrap();
    assert_eq!(rev(&mut rig, "house@sam", "github"), 2, "x@old moved");
    assert_eq!(rev(&mut rig, "house@samuel", "github"), 1, "x@new moved");
    rig.call("people.removePerson", &json!({"id": "samuel"}))
        .unwrap();
    assert_eq!(rev(&mut rig, "house@samuel", "github"), 2, "forget bumps");
}

#[test]
fn a_member_or_a_guest_run_may_not_close_drop_or_reopen() {
    let mut rig = rig();
    rig.c.person = Some("sam".to_owned());
    let before = rig.tables();
    for (m, p) in [
        ("people.secretClose", json!({"profile": "github/work"})),
        ("people.secretDrop", json!({"profile": "github/work"})),
        ("people.secretReopen", json!({"service": "github"})),
    ] {
        let (why, _) = died(&rig.call(m, &via(p)).unwrap());
        assert_eq!(why, "refused: not available to this run", "{m}");
    }
    assert_eq!(rig.tables(), before);
}

#[test]
fn reopening_a_connector_that_is_not_marked_changes_nothing() {
    let mut rig = rig();
    let before = rig.tables();
    let ans = rig
        .call("people.secretReopen", &via(json!({"service": "github"})))
        .unwrap();
    assert_eq!(ans["ok"], true);
    assert_eq!(rig.tables(), before);
}

#[test]
fn the_import_does_not_see_the_accounts_bookkeeping() {
    let mut rig = rig();
    close(&mut rig, "profile", "github/work");
    let conn = rig.core.conn();
    let full = crate::authority::snapshot(conn).unwrap();
    let rows = crate::authority::snapshot_rows(conn).unwrap();
    assert!(full.get("closing_profiles").is_some() && full.get("grant_revs").is_some());
    for k in [
        "grant_revs",
        "profile_incs",
        "closing_profiles",
        "closing_services",
        "inc_next",
    ] {
        assert!(rows.get(k).is_none(), "{k}");
    }
}

#[test]
fn a_disconnect_reaches_a_suspended_persons_row_and_moves_its_revision() {
    // an undo must not bring back a grant the owner took away while the person was suspended
    let mut rig = rig();
    rig.call(
        "people.secretGrant",
        &grant(&["house@sam"], "github", &["github/work"]),
    )
    .unwrap();
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    assert_eq!(
        rev(&mut rig, "house@sam", "github"),
        1,
        "a suspend moves nothing"
    );
    let ans = revoke(&mut rig, "house@sam", "github");
    assert_eq!(ans["ok"], true, "{ans}");
    assert_eq!(rev(&mut rig, "house@sam", "github"), 2);
    rig.call("people.undo", &json!({"id": "sam"})).unwrap();
    assert!(rig.tables()["grants"].get("house@sam").is_none());
}

#[test]
fn an_add_grant_joins_what_is_held_in_its_own_step_and_never_makes_a_profile() {
    // the host's give-a-key: a revoke that ran first is not undone, since the union is made under the write's own lock
    let mut rig = rig();
    for p in ["github/work", "github/home"] {
        rig.call("people.secretSet", &set(p, &["GITHUB_TOKEN"], None))
            .unwrap();
    }
    rig.call(
        "people.secretGrant",
        &grant(&["house"], "github", &["github/work"]),
    )
    .unwrap();
    let mut add = grant(&["house"], "github", &["github/home"]);
    add["add"] = json!(true);
    assert_eq!(rig.call("people.secretGrant", &add).unwrap()["ok"], true);
    assert_eq!(
        rig.tables()["grants"]["house"]["github"],
        json!(["github/work", "github/home"])
    );
    // a key revoked between the picker and the write is not brought back: the add finds the row as it is now
    rig.call(
        "people.secretRevoke",
        &via(json!({"agent": "house", "service": "github", "profile": "github/work"})),
    )
    .unwrap();
    let mut again = grant(&["house"], "github", &["github/home"]);
    again["add"] = json!(true);
    rig.call("people.secretGrant", &again).unwrap();
    assert_eq!(
        rig.tables()["grants"]["house"]["github"],
        json!("github/home")
    );
    // a profile that does not exist is refused, and nothing is made
    let before = rig.tables();
    let mut none = grant(&["house"], "github", &["github/nope"]);
    none["add"] = json!(true);
    let (why, _) = died(&rig.call("people.secretGrant", &none).unwrap());
    assert!(why.contains("does not exist"), "{why}");
    assert_eq!(rig.tables(), before);
}
