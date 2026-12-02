//! `people.secretRepoint` (O5a): the connector migration's step, the retired host profile's redirect in `secretGrant`, and
//! the `migrating` names `secretSet` takes for `<id>/default` alone. Each test names the `AccountGrantsO5` model rule it
//! holds (`model/AccountGrantsO5.tla`, results.md "O5 driver").
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::secret_writes::{died, grant, rig, set, spec, via};
use super::writes::Rig;

const INC: &str = "a1b2c3d4e5f60718";

fn acme(rig: &mut Rig) {
    // a host connector (no `secrets`), and the names a migration would copy
    spec(
        rig,
        "machine",
        "acme",
        &json!({"kind": "connector", "migrating": ["ACME_KEY"]}),
    );
    rig.call(
        "people.secretGrant",
        &grant(&["house", "house@sam"], "acme", &["acme/host"]),
    )
    .unwrap();
    // `pat` is revoked: a grant refuses them, so the rows a revoke kept are put in as the import left them
    // (a revoked person's row, and a retired agent's)
    for agent in ["house@pat", "gone"] {
        rig.core
            .conn()
            .execute(
                "INSERT INTO secret_grants (agent, service, profile, seq) VALUES (?1, 'acme', 'acme/host', 0)",
                [agent],
            )
            .unwrap();
    }
}

fn copy(rig: &mut Rig, inc: &str) {
    let mut p = set("acme/default", &["ACME_KEY"], None);
    p["inc"] = json!(inc);
    rig.call("people.secretSet", &p).unwrap();
}

fn repoint(rig: &mut Rig, inc: &str) -> Value {
    rig.call(
        "people.secretRepoint",
        &via(json!({"service": "acme", "from": "acme/host", "to": "acme/default", "toInc": inc})),
    )
    .unwrap()
}

fn rev(rig: &mut Rig, agent: &str) -> u64 {
    rig.tables()["grant_revs"][agent]["acme"]
        .as_u64()
        .unwrap_or(0)
}

fn row(rig: &mut Rig, agent: &str) -> Value {
    rig.tables()["grants"][agent]["acme"].clone()
}

#[test]
fn a_repoint_moves_every_row_including_a_cut_persons_and_a_retired_agents_and_moves_each_revision()
{
    // model: M3s with no person check (A2Cut), R-rev
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    let agents = ["house", "house@sam", "house@pat", "gone"];
    let before: Vec<u64> = agents.iter().map(|a| rev(&mut rig, a)).collect();
    let ans = repoint(&mut rig, INC);
    assert_eq!(ans["ok"], true);
    assert_eq!(ans["moved"], 4);
    for (agent, was) in agents.iter().zip(before) {
        assert_eq!(row(&mut rig, agent), json!("acme/default"), "{agent}");
        assert_eq!(rev(&mut rig, agent), was + 1, "{agent}: the row moved");
    }
    // another service's row is not touched
    assert_eq!(row(&mut rig, "house").clone(), json!("acme/default"));
    assert_eq!(rig.tables()["grants"]["house"]["github"], "github/work");
    assert_eq!(
        rig.tables()["retired_profiles"]["acme/host"],
        "acme/default"
    );
}

#[test]
fn a_repoint_again_is_a_no_op_that_answers_the_same() {
    // a driver that crashed after the repoint resumes here
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    repoint(&mut rig, INC);
    let before = rig.tables();
    let ans = repoint(&mut rig, INC);
    assert_eq!(
        (ans["ok"].clone(), ans["moved"].clone()),
        (json!(true), json!(0))
    );
    assert_eq!(rig.tables(), before);
}

#[test]
fn a_repoint_with_no_rows_still_retires_the_host_profile() {
    let mut rig = rig();
    spec(
        &rig,
        "machine",
        "acme",
        &json!({"kind": "connector", "migrating": ["ACME_KEY"]}),
    );
    copy(&mut rig, INC);
    assert_eq!(repoint(&mut rig, INC)["moved"], 0);
    assert_eq!(
        rig.tables()["retired_profiles"]["acme/host"],
        "acme/default"
    );
}

#[test]
fn a_repoint_is_refused_when_to_is_closing_missing_or_another_incarnation() {
    // model: R-live and R-incRefs on the repoint
    let mut rig = rig();
    acme(&mut rig);
    let params = |inc: &str| {
        via(json!({"service": "acme", "from": "acme/host", "to": "acme/default", "toInc": inc}))
    };
    let before = rig.tables();
    // to is missing
    let (why, _) = died(&rig.call("people.secretRepoint", &params(INC)).unwrap());
    assert!(why.contains("no profile 'acme/default'"), "{why}");
    copy(&mut rig, INC);
    let before_set = rig.tables();
    // to was re-made: not the incarnation the values went to
    let (why, _) = died(
        &rig.call("people.secretRepoint", &params("0123456789abcdef"))
            .unwrap(),
    );
    assert!(why.contains("re-made"), "{why}");
    // to is closing
    rig.call(
        "people.secretClose",
        &via(json!({"profile": "acme/default"})),
    )
    .unwrap();
    let marked = rig.tables();
    let (why, _) = died(&rig.call("people.secretRepoint", &params(INC)).unwrap());
    assert!(why.contains("being deleted"), "{why}");
    assert_eq!(rig.tables(), marked, "a refusal writes nothing");
    assert!(before_set["retired_profiles"].is_null() && before["retired_profiles"].is_null());
    // the connector is closing
    let mut rig = self::rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    rig.call("people.secretClose", &via(json!({"service": "acme"})))
        .unwrap();
    let (why, _) = died(&rig.call("people.secretRepoint", &params(INC)).unwrap());
    assert!(why.contains("being removed"), "{why}");
}

#[test]
fn a_grant_naming_a_retired_host_profile_lands_on_default() {
    // model: M2c with the m3 loop as one step: a stale connect that read the file before the migration
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    repoint(&mut rig, INC);
    rig.call(
        "people.secretGrant",
        &grant(&["coder"], "acme", &["acme/host"]),
    )
    .unwrap();
    assert_eq!(row(&mut rig, "coder"), json!("acme/default"));
    // with the checks: a stale ifRev is refused, a current one is redirected
    let now = rev(&mut rig, "house");
    let mut stale = grant(&["house"], "acme", &["acme/host"]);
    stale["ifRev"] = json!({"house": now - 1});
    let (why, _) = died(&rig.call("people.secretGrant", &stale).unwrap());
    assert!(why.contains("grant changed while this ran"), "{why}");
    let mut fresh = grant(&["house"], "acme", &["acme/host"]);
    fresh["ifRev"] = json!({"house": now});
    rig.call("people.secretGrant", &fresh).unwrap();
    assert_eq!(row(&mut rig, "house"), json!("acme/default"));
    // the person check still holds for the written row
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["house@pat"], "acme", &["acme/host"]),
        )
        .unwrap(),
    );
    assert!(why.contains("revoked or suspended"), "{why}");
}

#[test]
fn a_redirected_grant_is_refused_when_default_is_closing_or_gone() {
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    repoint(&mut rig, INC);
    rig.call(
        "people.secretClose",
        &via(json!({"profile": "acme/default"})),
    )
    .unwrap();
    let marked = rig.tables();
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["coder"], "acme", &["acme/host"]),
        )
        .unwrap(),
    );
    assert!(why.contains("being deleted"), "{why}");
    assert_eq!(rig.tables(), marked);
    // dropped: the mark goes with the profile, and the grant is refused because default is gone
    rig.call(
        "people.secretDrop",
        &via(json!({"profile": "acme/default"})),
    )
    .unwrap();
    let (why, _) = died(
        &rig.call(
            "people.secretGrant",
            &grant(&["coder"], "acme", &["acme/host"]),
        )
        .unwrap(),
    );
    assert!(why.contains("does not exist"), "{why}");
}

#[test]
fn removing_the_connector_clears_the_retired_mark() {
    // ids are never reused, but a mark must not outlive its profile
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    repoint(&mut rig, INC);
    rig.call("people.secretClose", &via(json!({"service": "acme"})))
        .unwrap();
    rig.call("people.secretDrop", &via(json!({"service": "acme"})))
        .unwrap();
    assert!(
        rig.tables()
            .get("retired_profiles")
            .is_none_or(|m| m.as_object().is_none_or(serde_json::Map::is_empty))
    );
}

#[test]
fn only_the_owner_repoints_and_only_through_the_daemon_with_the_params_the_table_names() {
    let mut rig = rig();
    acme(&mut rig);
    copy(&mut rig, INC);
    let ok = json!({"service": "acme", "from": "acme/host", "to": "acme/default", "toInc": INC});
    // the door's strict check: the row takes these, and none other
    crate::call::check(
        kith_api::Principal::Owner,
        "people.secretRepoint",
        &via(ok.clone()),
    )
    .unwrap();
    let mut extra = via(ok.clone());
    extra["nope"] = json!(1);
    assert!(
        crate::call::check(kith_api::Principal::Owner, "people.secretRepoint", &extra).is_err()
    );
    for who in [
        kith_api::Principal::Member,
        kith_api::Principal::Bot,
        kith_api::Principal::RunToken,
        kith_api::Principal::Host,
    ] {
        assert!(
            crate::call::check(who, "people.secretRepoint", &via(ok.clone())).is_err(),
            "{who:?} may not"
        );
    }
    // without viaSwitch the core refuses
    let e = rig.call("people.secretRepoint", &ok).unwrap_err();
    assert!(e.contains("needs viaSwitch"), "{e}");
    // a member's or guest's run
    rig.c.person = Some("sam".to_owned());
    let (why, _) = died(&rig.call("people.secretRepoint", &via(ok)).unwrap());
    assert_eq!(why, "refused: not available to this run");
}

#[test]
fn set_takes_a_migrating_name_for_default_without_a_grant_and_nothing_else() {
    // MUST 1, and the model's fact: set refuses undeclared names outside the driver's <id>/default case
    let mut rig = rig();
    acme(&mut rig);
    let refused = |rig: &mut Rig, p: Value| {
        let (why, _) = died(&rig.call("people.secretSet", &p).unwrap());
        assert!(why.contains("declares; nothing stored"), "{why}");
    };
    // ok: default, no grant
    let mut p = set("acme/default", &["ACME_KEY"], None);
    p["inc"] = json!(INC);
    assert_eq!(rig.call("people.secretSet", &p).unwrap()["ok"], true);
    // refused with a grant (a Key card)
    refused(&mut rig, set("acme/default", &["ACME_KEY"], Some("house")));
    // refused for another profile of the connector
    refused(&mut rig, set("acme/work", &["ACME_KEY"], None));
    // refused for the host's own
    refused(&mut rig, set("acme/host", &["ACME_KEY"], None));
    // refused for a name the file declares nowhere
    refused(&mut rig, set("acme/default", &["OTHER"], None));
    // a service with no `migrating` takes only `secrets`, as before
    refused(&mut rig, set("github/default", &["NOPE"], None));
    let mut ok = set("github/default", &["GITHUB_TOKEN"], None);
    ok["inc"] = json!("fedcba9876543210");
    assert_eq!(rig.call("people.secretSet", &ok).unwrap()["ok"], true);
}

#[test]
fn a_repoint_is_refused_while_default_lacks_a_key_the_connector_declares() {
    // model: A3Vals. A `connect --profile acme/default` before the migration can make an empty default
    let mut rig = rig();
    acme(&mut rig);
    rig.call(
        "people.secretGrant",
        &grant(&["coder"], "acme", &["acme/default"]),
    )
    .unwrap();
    let before = rig.tables();
    let ans = rig
        .call(
            "people.secretRepoint",
            &via(
                json!({"service": "acme", "from": "acme/host", "to": "acme/default", "toInc": "0"}),
            ),
        )
        .unwrap();
    let (why, _) = died(&ans);
    assert!(why.contains("does not hold every key"), "{why}");
    assert_eq!(rig.tables(), before);
}
