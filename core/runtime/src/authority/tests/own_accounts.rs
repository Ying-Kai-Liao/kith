//! A guest's own account of a connector (docs/plans/guest-own-connectors.md; model `GuestAccounts.tla`): the owner's
//! switch on a share, the person's profile, the `agent@person` row, and what takes them away. Each test names the model
//! step it holds. Everything runs through the daemon's path (`viaSwitch`), as the host calls it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, spec, via};
use super::writes::Rig;

/// The secret writers' rig, and a Drive connector the owner's own `secret-grant` can name.
fn rig() -> Rig {
    let rig = super::secret_writes::rig();
    spec(
        &rig,
        "machine",
        "googledrive",
        &json!({"kind": "connector"}),
    );
    rig
}

fn on(rig: &mut Rig, agent: &str, person: &str) -> Value {
    rig.call(
        "people.ownAccounts",
        &via(json!({"agent": agent, "person": person})),
    )
    .unwrap()
}

fn off(rig: &mut Rig, agent: &str, person: &str) -> Value {
    rig.call(
        "people.ownAccounts",
        &via(json!({"agent": agent, "person": person, "off": true})),
    )
    .unwrap()
}

fn make(rig: &mut Rig, person: &str, profile: &str) -> Value {
    rig.call(
        "people.ownProfileCreate",
        &via(json!({"person": person, "profile": profile, "start": person})),
    )
    .unwrap()
}

fn use_it(rig: &mut Rig, agent: &str, person: &str, profile: &str) -> Value {
    rig.call(
        "people.ownAccountUse",
        &via(json!({"agent": agent, "person": person, "profile": profile})),
    )
    .unwrap()
}

fn row(rig: &mut Rig, key: &str) -> Value {
    rig.tables()["grants"][key].clone()
}

/// sam (who has `house`) and ann (who has nothing), with sam's switch on and her Drive account made and in use.
fn connected() -> Rig {
    let mut rig = rig();
    rig.call("people.addPerson", &json!({"id": "ann", "name": "Ann"}))
        .unwrap();
    assert_eq!(on(&mut rig, "house", "sam")["ownAccounts"], true);
    assert_eq!(make(&mut rig, "sam", "googledrive/g-1")["ok"], true);
    assert_eq!(
        use_it(&mut rig, "house", "sam", "googledrive/g-1")["ok"],
        true
    );
    rig
}

fn refused(ans: &Value) -> String {
    died(ans).0
}

#[test]
fn the_switch_is_off_until_the_owner_turns_it_on_and_is_kept_on_the_share_row() {
    let mut rig = rig();
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );
    on(&mut rig, "house", "sam");
    assert_eq!(
        rig.tables()["members"]["house"]["sam"]["own_accounts"],
        true
    );
    // the secrets view and the share listing carry it
    let view = rig.call("people.secretsView", &json!({})).unwrap();
    assert_eq!(
        view["auth"]["members"]["house"]["sam"]["own_accounts"],
        true
    );
    let list = rig.call("people.list", &json!({"agent": "house"})).unwrap();
    assert_eq!(list["rows"][0]["own_accounts"], true);
    off(&mut rig, "house", "sam");
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );
}

#[test]
fn the_switch_is_refused_for_an_unshared_agent_the_owner_and_a_stranger() {
    let mut rig = rig();
    for (agent, person, want) in [
        ("garden", "sam", "garden is not shared with sam"),
        ("house", "kai", "is the owner"),
        ("house", "nobody", "no person 'nobody'"),
    ] {
        let ans = rig
            .call(
                "people.ownAccounts",
                &via(json!({"agent": agent, "person": person})),
            )
            .unwrap();
        assert!(refused(&ans).contains(want), "{agent}/{person}: {ans}");
    }
}

#[test]
fn a_profile_is_the_persons_marked_by_person_and_the_same_call_again_answers_the_same() {
    let mut rig = rig();
    let first = make(&mut rig, "sam", "googledrive/g-1");
    let p = rig.tables()["profiles"]["googledrive/g-1"].clone();
    assert_eq!(p["person"], "sam");
    assert_eq!(p["by_person"], true);
    assert_eq!(
        rig.tables()["profile_incs"]["googledrive/g-1"],
        first["inc"]
    );
    let again = make(&mut rig, "sam", "googledrive/g-1");
    assert_eq!(again["inc"], first["inc"], "a retry makes no second one");
    // someone else's name is refused, and the account `host` is the host's
    rig.call("people.addPerson", &json!({"id": "ann"})).unwrap();
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "ann", "profile": "googledrive/g-1", "start": "ann"})),
        )
        .unwrap();
    assert!(refused(&ans).contains("exists already"), "{ans}");
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/host", "start": "sam"})),
        )
        .unwrap();
    assert_eq!(died(&ans).1, 2);
    // `default` is the connector's own account too (the host and oauth treat it like `host`)
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/default", "start": "sam"})),
        )
        .unwrap();
    assert_eq!(died(&ans).1, 2);
    // a finish with no start is refused: it would be unfenced
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/g-7"})),
        )
        .unwrap();
    assert_eq!(died(&ans).1, 2, "{ans}");
}

#[test]
fn a_profile_is_refused_for_a_person_cut_off_unknown_the_owner_or_in_another_start() {
    // model: FinishSignIn with FinishFence (brk-nofence, brk-late-finish)
    let mut rig = rig();
    let before = rig.tables();
    for (person, extra, want) in [
        ("pat", json!({}), "revoked or suspended"),
        ("nobody", json!({}), "no person"),
        ("kai", json!({}), "is the owner"),
        ("sam", json!({"start": "samuel"}), "not in the start"),
    ] {
        let mut p = json!({"person": person, "profile": "googledrive/g-9", "start": person});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        let ans = rig.call("people.ownProfileCreate", &via(p)).unwrap();
        assert!(refused(&ans).contains(want), "{person}: {ans}");
    }
    assert_eq!(rig.tables(), before, "a refusal writes nothing");
    // the right start is the person's first id
    let ok = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/g-9", "start": "sam"})),
        )
        .unwrap();
    assert_eq!(ok["ok"], true);
    // a person who went by another id is the same one: canonical inside the write, and the first id still names the start
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    let ok = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/g-8", "start": "sam"})),
        )
        .unwrap();
    assert_eq!(ok["person"], "anna");
    assert_eq!(
        rig.tables()["profiles"]["googledrive/g-8"]["person"],
        "anna"
    );
}

#[test]
fn a_profile_that_is_being_deleted_is_not_made_again() {
    let mut rig = rig();
    make(&mut rig, "sam", "googledrive/g-1");
    rig.call(
        "people.ownAccountDisconnect",
        &via(json!({"person": "sam", "profile": "googledrive/g-1"})),
    )
    .unwrap();
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/g-1", "start": "sam"})),
        )
        .unwrap();
    assert!(refused(&ans).contains("being deleted"), "{ans}");
}

#[test]
fn use_writes_the_row_once_and_a_second_use_changes_nothing() {
    // model: RequestGrant with AllowInTx
    let mut rig = connected();
    assert_eq!(
        row(&mut rig, "house@sam"),
        json!({"googledrive": "googledrive/g-1"})
    );
    let rev = rig.tables()["grant_revs"]["house@sam"]["googledrive"].clone();
    use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert_eq!(
        rig.tables()["grant_revs"]["house@sam"]["googledrive"],
        rev,
        "the same write moves no revision"
    );
    // a caller that read an older revision is refused
    let ans = rig
        .call(
            "people.ownAccountUse",
            &via(json!({"agent": "house", "person": "sam", "profile": "googledrive/g-1", "ifRev": 0})),
        )
        .unwrap();
    assert!(refused(&ans).contains("changed while this ran"), "{ans}");
}

#[test]
fn use_is_refused_with_the_switch_off_unshared_cut_off_or_a_profile_of_someone_else() {
    // model: RequestGrant's guards (brk-split, brk-late-grant, brk-reuse)
    let mut rig = rig();
    make(&mut rig, "sam", "googledrive/g-1");
    rig.call("people.addPerson", &json!({"id": "ann"})).unwrap();
    make(&mut rig, "ann", "googledrive/g-2");
    let before = rig.tables();
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(
        refused(&ans).contains("has not allowed"),
        "switch off: {ans}"
    );
    on(&mut rig, "house", "sam");
    for (agent, person, profile, want) in [
        ("garden", "sam", "googledrive/g-1", "not shared"),
        (
            "house",
            "sam",
            "googledrive/g-2",
            "not an account sam connected",
        ),
        (
            "house",
            "sam",
            "github/work",
            "not an account sam connected",
        ),
        ("house", "pat", "googledrive/g-1", "revoked or suspended"),
        ("house", "kai", "googledrive/g-1", "is the owner"),
    ] {
        let ans = use_it(&mut rig, agent, person, profile);
        assert!(
            refused(&ans).contains(want),
            "{agent}/{person}/{profile}: {ans}"
        );
    }
    assert!(rig.tables()["grants"].get("house@sam").is_none());
    assert_eq!(
        rig.tables()["people"],
        before["people"],
        "nothing else moved"
    );
    // a person cut off after the switch is on is refused too, and undo lets the same write through
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("revoked or suspended"), "{ans}");
    rig.call("people.undo", &json!({"id": "sam"})).unwrap();
    assert_eq!(
        use_it(&mut rig, "house", "sam", "googledrive/g-1")["ok"],
        true
    );
}

#[test]
fn use_does_not_overwrite_a_row_the_owner_wrote() {
    let mut rig = rig();
    on(&mut rig, "house", "sam");
    make(&mut rig, "sam", "googledrive/g-1");
    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "github", "profiles": ["github/work"]})),
    )
    .unwrap();
    // a different connector is the guest's to add; the owner's github row is untouched by anything below
    use_it(&mut rig, "house", "sam", "googledrive/g-1");
    off(&mut rig, "house", "sam");
    assert_eq!(row(&mut rig, "house@sam"), json!({"github": "github/work"}));
    // and an owner's row of the connector itself is not replaced by the person
    on(&mut rig, "house", "sam");
    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "googledrive", "profiles": ["googledrive/mine"]})),
    )
    .unwrap();
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("owner made"), "{ans}");
}

#[test]
fn the_persons_unuse_and_disconnect_take_their_rows_back_without_the_owner() {
    let mut rig = connected();
    rig.call(
        "people.ownAccountUnuse",
        &via(json!({"agent": "house", "person": "sam", "service": "googledrive"})),
    )
    .unwrap();
    assert!(rig.tables()["grants"].get("house@sam").is_none());
    // the account stays theirs, and Use works again
    use_it(&mut rig, "house", "sam", "googledrive/g-1");
    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "github", "profiles": ["github/work"]})),
    )
    .unwrap();
    let ans = rig
        .call(
            "people.ownAccountDisconnect",
            &via(json!({"person": "sam", "profile": "googledrive/g-1"})),
        )
        .unwrap();
    assert_eq!(ans["ok"], true);
    let t = rig.tables();
    assert_eq!(t["grants"]["house@sam"], json!({"github": "github/work"}));
    assert_eq!(
        t["closing_profiles"]["googledrive/g-1"], ans["inc"],
        "marked, for the token's deletion to follow"
    );
    // twice answers the same; someone else's account is refused
    let again = rig
        .call(
            "people.ownAccountDisconnect",
            &via(json!({"person": "sam", "profile": "googledrive/g-1"})),
        )
        .unwrap();
    assert_eq!(again["inc"], ans["inc"]);
    let ans = rig
        .call(
            "people.ownAccountDisconnect",
            &via(json!({"person": "pat", "profile": "googledrive/g-1"})),
        )
        .unwrap();
    assert!(refused(&ans).contains("not an account"), "{ans}");
    // use refuses while the mark holds
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("being deleted"), "{ans}");
}

#[test]
fn switching_off_deletes_their_rows_in_the_same_write_and_on_again_brings_none_back() {
    // model: SwitchOff; UI answer: on again does not restore
    let mut rig = connected();
    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "github", "profiles": ["github/work"]})),
    )
    .unwrap();
    let ans = off(&mut rig, "house", "sam");
    assert_eq!(ans["dropped"], 1);
    assert_eq!(row(&mut rig, "house@sam"), json!({"github": "github/work"}));
    // their account is theirs and stays (other agents may use it)
    assert!(rig.tables()["profiles"].get("googledrive/g-1").is_some());
    on(&mut rig, "house", "sam");
    assert_eq!(row(&mut rig, "house@sam"), json!({"github": "github/work"}));
    use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert_eq!(row(&mut rig, "house@sam")["googledrive"], "googledrive/g-1");
}

#[test]
fn an_unshare_deletes_their_rows_and_the_switch_with_the_share() {
    let mut rig = connected();
    rig.call("people.revoke", &json!({"person": "sam", "agent": "house"}))
        .unwrap();
    let t = rig.tables();
    assert!(t["grants"].get("house@sam").is_none());
    assert!(t["members"].get("house").is_none());
    // shared again: the switch is off, the rows are gone
    rig.call(
        "people.grant",
        &json!({"person": "sam", "agent": "house", "preset": "member"}),
    )
    .unwrap();
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("has not allowed"), "{ans}");
}

#[test]
fn the_owner_removing_their_row_turns_the_switch_off_so_the_guest_cannot_write_it_back() {
    // model: OwnerCut (brk-owner-cut), G8; the existing owner paths are the ledger removal and `secret-revoke`
    let mut rig = connected();
    rig.call(
        "people.removeGrant",
        &json!({"key": "service:house:sam:googledrive/g-1"}),
    )
    .unwrap();
    assert!(rig.tables()["grants"].get("house@sam").is_none());
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("has not allowed"), "{ans}");

    for revoke in [
        json!({"agent": "house@sam", "service": "googledrive", "profile": "googledrive/g-1"}),
        json!({"agent": "house@sam", "service": "googledrive"}),
    ] {
        on(&mut rig, "house", "sam");
        use_it(&mut rig, "house", "sam", "googledrive/g-1");
        assert!(rig.tables()["grants"].get("house@sam").is_some());
        rig.call("people.secretRevoke", &via(revoke)).unwrap();
        assert!(rig.tables()["grants"].get("house@sam").is_none());
        assert!(
            rig.tables()["members"]["house"]["sam"]
                .get("own_accounts")
                .is_none()
        );
    }
}

#[test]
fn the_owner_cannot_write_a_persons_own_account_onto_a_row_it_does_not_belong_on() {
    // G5 and G6 for the owner's own writer
    let mut rig = rig();
    make(&mut rig, "sam", "googledrive/g-1");
    for agents in [json!(["house@sam"]), json!(["house"]), json!(["house@pat"])] {
        let ans = rig
            .call(
                "people.secretGrant",
                &via(json!({"agents": agents, "service": "googledrive", "profiles": ["googledrive/g-1"]})),
            )
            .unwrap();
        assert_eq!(died(&ans).1, 1, "{ans}");
    }
    assert!(rig.tables()["grants"].get("house@sam").is_none());
    assert!(
        rig.tables()["grants"]
            .get("house")
            .is_some_and(|g| g.get("googledrive").is_none())
    );
    on(&mut rig, "house", "sam");
    let ans = rig
        .call(
            "people.secretGrant",
            &via(json!({"agents": ["house@sam"], "service": "googledrive", "profiles": ["googledrive/g-1"]})),
        )
        .unwrap();
    assert_eq!(ans["ok"], true);
}

#[test]
fn a_suspension_leaves_the_switch_and_the_rows_and_undo_finds_them_as_they_were() {
    let mut rig = connected();
    let before = rig.tables();
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    let t = rig.tables();
    assert_eq!(t["members"], before["members"]);
    assert_eq!(t["grants"], before["grants"]);
    assert_eq!(t["profiles"], before["profiles"]);
    rig.call("people.undo", &json!({"id": "sam"})).unwrap();
    let t = rig.tables();
    assert_eq!(t["members"], before["members"]);
    assert_eq!(t["grants"], before["grants"]);
}

#[test]
fn a_rename_moves_the_switch_the_row_and_the_profile_together_and_a_late_call_lands_on_the_new_id()
{
    // model: Rename (brk-rename-split, brk-rename-split-g5): nothing is keyed by an id that is not the current one
    let mut rig = connected();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    let t = rig.tables();
    assert_eq!(t["members"]["house"]["anna"]["own_accounts"], true);
    assert!(t["members"]["house"].get("sam").is_none());
    assert_eq!(
        t["grants"]["house@anna"],
        json!({"googledrive": "googledrive/g-1"})
    );
    assert!(t["grants"].get("house@sam").is_none());
    assert_eq!(t["profiles"]["googledrive/g-1"]["person"], "anna");
    assert_eq!(t["profiles"]["googledrive/g-1"]["by_person"], true);
    // a caller that still has the old id: the same person, and the same row
    assert_eq!(
        use_it(&mut rig, "house", "sam", "googledrive/g-1")["person"],
        "anna"
    );
    assert_eq!(rig.tables()["grants"], t["grants"]);
    off(&mut rig, "house", "sam");
    let t = rig.tables();
    assert!(t["grants"].get("house@anna").is_none());
    assert!(t["grants"].get("house@sam").is_none());
    // a second connector made under the old id is under the new one
    make(&mut rig, "sam", "slack2/a-1");
    assert_eq!(rig.tables()["profiles"]["slack2/a-1"]["person"], "anna");
}

#[test]
fn a_removal_drops_the_row_with_the_person_and_keeps_the_profile_for_the_tokens_deletion() {
    let mut rig = connected();
    rig.call("people.removePerson", &json!({"id": "sam"}))
        .unwrap();
    let t = rig.tables();
    assert!(t["grants"].get("house@sam").is_none());
    assert!(t["members"].get("house").is_none());
    assert!(t["profiles"].get("googledrive/g-1").is_some());
    // nothing can be made or used for the removed id
    let ans = make(&mut rig, "sam", "googledrive/g-5");
    assert!(refused(&ans).contains("no person"), "{ans}");
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-1");
    assert!(refused(&ans).contains("no person"), "{ans}");
}

#[test]
fn use_and_the_owners_grant_refuse_the_connectors_own_account_names() {
    // a hand-made profile named `default` or `host` marked by_person (an older row) is still never used or granted
    let mut rig = rig();
    on(&mut rig, "house", "sam");
    for name in ["googledrive/default", "googledrive/host"] {
        let ans = use_it(&mut rig, "house", "sam", name);
        assert!(refused(&ans).contains("connector's own account"), "{ans}");
    }
}

#[test]
fn the_owners_other_commands_cannot_place_move_lend_or_close_a_persons_own_account() {
    let mut rig = connected();
    rig.call("people.addPerson", &json!({"id": "carol"}))
        .unwrap();
    let before = rig.tables();
    let set = rig
        .call(
            "people.secretSet",
            &via(json!({"profile": "googledrive/g-1", "vars": ["TOKEN"], "grant": "house"})),
        )
        .unwrap();
    assert!(refused(&set).contains("own account"), "{set}");
    let owner = rig
        .call(
            "people.secretOwner",
            &via(json!({"profile": "googledrive/g-1", "person": "carol"})),
        )
        .unwrap();
    assert!(refused(&owner).contains("own account"), "{owner}");
    let share = rig
        .call(
            "people.secretShare",
            &via(json!({"profile": "googledrive/g-1", "ids": ["carol"]})),
        )
        .unwrap();
    assert!(refused(&share).contains("own account"), "{share}");
    let repoint = rig
        .call(
            "people.secretRepoint",
            &via(json!({"service": "googledrive", "from": "googledrive/host", "to": "googledrive/g-1", "toInc": "0"})),
        )
        .unwrap();
    assert!(refused(&repoint).contains("own account"), "{repoint}");
    assert_eq!(rig.tables(), before, "each refusal writes nothing");
}

#[test]
fn the_owner_replacing_or_closing_their_row_turns_the_switch_off() {
    // G8 on the owner's other paths
    let mut rig = connected();
    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "googledrive", "profiles": ["googledrive/mine"]})),
    )
    .unwrap();
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );

    let mut rig = connected();
    rig.call(
        "people.secretClose",
        &via(json!({"profile": "googledrive/g-1"})),
    )
    .unwrap();
    assert!(
        rig.tables()["members"]["house"]["sam"]
            .get("own_accounts")
            .is_none()
    );
    assert!(rig.tables()["grants"].get("house@sam").is_none());
}

#[test]
fn a_revoke_of_a_profile_that_is_not_on_the_row_leaves_the_switch() {
    let mut rig = connected();
    rig.call(
        "people.secretRevoke",
        &via(
            json!({"agent": "house@sam", "service": "googledrive", "profile": "googledrive/other"}),
        ),
    )
    .unwrap();
    assert_eq!(
        rig.tables()["members"]["house"]["sam"]["own_accounts"],
        true
    );
    assert!(rig.tables()["grants"].get("house@sam").is_some());
}

#[test]
fn switching_off_for_an_unshared_or_removed_person_answers_ok() {
    let mut rig = rig();
    assert_eq!(off(&mut rig, "garden", "sam")["ok"], true);
    assert_eq!(off(&mut rig, "house", "nobody")["ok"], true);
}

#[test]
fn a_removal_marks_the_persons_own_accounts_closing_under_every_id_they_went_by() {
    let mut rig = connected();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    make(&mut rig, "sam", "slack2/a-1");
    rig.call("people.removePerson", &json!({"id": "anna"}))
        .unwrap();
    let t = rig.tables();
    assert!(t["closing_profiles"].get("googledrive/g-1").is_some());
    assert!(t["closing_profiles"].get("slack2/a-1").is_some());
}

#[test]
fn a_grant_that_swaps_one_own_account_for_another_is_refused_and_for_an_owners_cuts() {
    // the switch is read before it goes off, so g-2 cannot land on the row the same write cut g-1 from
    let mut rig = connected();
    make(&mut rig, "sam", "googledrive/g-2");
    let before = rig.tables();
    let ans = rig
        .call(
            "people.secretGrant",
            &via(json!({"agents": ["house@sam"], "service": "googledrive", "profiles": ["googledrive/g-2"]})),
        )
        .unwrap();
    assert!(refused(&ans).contains("take it off first"), "{ans}");
    assert_eq!(rig.tables(), before, "nothing changed");

    rig.call(
        "people.secretGrant",
        &via(json!({"agents": ["house@sam"], "service": "googledrive", "profiles": ["googledrive/mine"]})),
    )
    .unwrap();
    let t = rig.tables();
    assert!(t["members"]["house"]["sam"].get("own_accounts").is_none());
    assert_eq!(t["grants"]["house@sam"]["googledrive"], "googledrive/mine");
}

/// Writes rows straight into the tables, as an older id's leftovers would sit.
fn set_tables(rig: &mut Rig, patch: &Value) {
    crate::authority::store::run(&mut rig.core, &rig.c, |a| {
        for (k, v) in patch.as_object().unwrap() {
            a[k] = v.clone();
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_removal_deletes_their_agent_rows_under_every_id_they_went_by_and_closes_their_accounts() {
    // P4, G4: a renamed person's rows go under the old id too, in the removal's write
    let mut rig = connected();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    set_tables(
        &mut rig,
        &json!({"grants": {
            "house@anna": {"googledrive": "googledrive/g-1"},
            "house@sam": {"googledrive": "googledrive/g-1"},
            "garden@sam": {"slack": "slack/mine"},
        }}),
    );
    rig.call("people.removePerson", &json!({"id": "anna"}))
        .unwrap();
    let t = rig.tables();
    for key in ["house@anna", "house@sam", "garden@sam"] {
        assert!(t["grants"].get(key).is_none(), "{key}: {}", t["grants"]);
    }
    assert!(t["closing_profiles"].get("googledrive/g-1").is_some());
    // asking again (a retry after a failed step elsewhere) changes nothing and is no error
    let again = rig.tables();
    rig.call("people.removePerson", &json!({"id": "anna"}))
        .unwrap();
    assert_eq!(rig.tables()["grants"], again["grants"]);
    assert!(
        rig.tables()["closing_profiles"]
            .get("googledrive/g-1")
            .is_some()
    );
}

#[test]
fn a_removal_cannot_be_undone_into_the_guests_own_accounts() {
    // The core's removal (the host's `forget_whole`, a fresh start): rows gone, accounts closing, and an undo finds no
    // person to restore anything for. The host's End (Remove, leave) is the host sweep's `end_marks` (tests in guest_tests).
    let mut rig = connected();
    rig.call("people.removePerson", &json!({"id": "sam"}))
        .unwrap();
    let after = rig.tables();
    assert!(after["closing_profiles"].get("googledrive/g-1").is_some());
    let _ = rig.call("people.undo", &json!({"id": "sam"}));
    let t = rig.tables();
    assert!(t["grants"].get("house@sam").is_none());
    assert!(t["people"].get("sam").is_none());
    assert!(t["members"].get("house").is_none());
    assert_eq!(t["closing_profiles"], after["closing_profiles"]);
    // the id is retired: nobody made under it, and no account is made for it by a late finish
    let ans = make(&mut rig, "sam", "googledrive/g-9");
    assert!(refused(&ans).contains("no person"), "{ans}");
    assert!(rig.tables()["profiles"].get("googledrive/g-9").is_none());
}

#[test]
fn an_account_made_in_the_window_before_the_removal_lands_is_closed_by_it() {
    // The host forgets its rows first and the core's removal last. Until then the person is live, so an account may
    // still be made (the host's fence is its pending row, gone by then); the removal then marks it closing, so its
    // token is deleted by the sweep whichever order the two finish in.
    let mut rig = connected();
    assert_eq!(make(&mut rig, "sam", "googledrive/g-late")["ok"], true);
    rig.call("people.removePerson", &json!({"id": "sam"}))
        .unwrap();
    let t = rig.tables();
    assert!(t["closing_profiles"].get("googledrive/g-late").is_some());
    assert!(t["closing_profiles"].get("googledrive/g-1").is_some());
    // after it, nothing can be made, even by a finish that began long before
    let ans = rig
        .call(
            "people.ownProfileCreate",
            &via(json!({"person": "sam", "profile": "googledrive/g-x", "start": "sam"})),
        )
        .unwrap();
    assert!(refused(&ans).contains("no person"), "{ans}");
}

#[test]
fn unsharing_by_an_old_id_drops_the_current_ids_rows_and_switch() {
    let mut rig = connected();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    rig.call("people.revoke", &json!({"person": "sam", "agent": "house"}))
        .unwrap();
    let t = rig.tables();
    assert!(t["grants"].get("house@anna").is_none(), "{}", t["grants"]);
    assert!(t["members"].get("house").is_none(), "{}", t["members"]);
}

#[test]
fn a_suspended_guest_is_refused_new_use_and_the_undo_finds_the_rows_and_tokens_as_they_were() {
    let mut rig = connected();
    make(&mut rig, "sam", "googledrive/g-2");
    let before = rig.tables();
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    let ans = use_it(&mut rig, "house", "sam", "googledrive/g-2");
    assert!(refused(&ans).contains("revoked or suspended"), "{ans}");
    let ans = make(&mut rig, "sam", "googledrive/g-3");
    assert!(refused(&ans).contains("revoked or suspended"), "{ans}");
    let t = rig.tables();
    // nothing of theirs closed, nothing deleted
    assert_eq!(t["grants"], before["grants"]);
    assert_eq!(t["profiles"], before["profiles"]);
    assert_eq!(t["closing_profiles"], before["closing_profiles"]);
    rig.call("people.undo", &json!({"id": "sam"})).unwrap();
    let t = rig.tables();
    assert_eq!(t["grants"], before["grants"]);
    assert_eq!(t["members"], before["members"]);
    assert_eq!(
        use_it(&mut rig, "house", "sam", "googledrive/g-2")["ok"],
        true
    );
}

#[test]
fn a_removal_by_an_old_id_is_refused_and_changes_nothing() {
    let mut rig = connected();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "anna"}))
        .unwrap();
    let before = rig.tables();
    let e = rig
        .call("people.removePerson", &json!({"id": "sam"}))
        .unwrap_err();
    assert!(e.contains("renamed to anna"), "{e}");
    assert_eq!(rig.tables(), before);
}
