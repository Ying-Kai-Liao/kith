use super::*;
use serde_json::json;

fn guest(
    id: &str,
    mode: &str,
    deny: &[&str],
    helpers: &[&str],
    read: &[&str],
    write: &[&str],
    domains: &[&str],
) -> Value {
    json!({"person": id, "owner": false, "allowed": true, "held": false, "why": "", "mode": mode, "trusted": false,
           "deny": deny, "helpers": helpers, "model": "x", "env": {"A": "1"}, "jobs": ["j"], "doors": ["d@1"],
           "access": {"read": read, "write": write, "domains": domains}})
}

fn held(have: &[String], write: &[String], path: &str) -> bool {
    have.iter()
        .chain(write)
        .any(|r| path == r || path.starts_with(&format!("{}/", r.trim_end_matches('/'))))
}

#[test]
fn two_guests_meet() {
    let a = guest(
        "a",
        "acceptEdits",
        &["Bash(rm:*)"],
        &["h1", "h2"],
        &["/p/x"],
        &["/p/w"],
        &["a.com", "b.com"],
    );
    let b = guest(
        "b",
        "default",
        &["WebFetch"],
        &["h2"],
        &["/p"],
        &[],
        &["b.com"],
    );
    let g = room_grant("scout", &[a, b]).unwrap();
    assert_eq!(g.mode, "default");
    assert_eq!(g.deny, ["Bash(rm:*)", "WebFetch"]);
    assert_eq!(g.helpers, ["h2"]);
    assert_eq!(g.domains, ["b.com"]);
    assert_eq!(g.read, ["/p/w", "/p/x"]);
    assert!(g.write.is_empty() && g.env.is_empty());
    assert_eq!(
        (g.jobs, g.doors),
        (vec!["j".to_owned()], vec!["d@1".to_owned()])
    );
    assert!(g.model.is_empty() && !g.trusted);
}

#[test]
fn jobs_and_doors_are_the_ones_every_person_has() {
    let mut a = guest("a", "default", &[], &[], &[], &[], &[]);
    let mut b = guest("b", "default", &[], &[], &[], &[], &[]);
    a["jobs"] = json!(["video", "mail"]);
    a["doors"] = json!(["render@1", "send@1"]);
    b["jobs"] = json!(["video"]);
    b["doors"] = json!(["render@1"]);
    let g = room_grant("scout", &[a.clone(), b.clone()]).unwrap();
    assert_eq!(
        (g.jobs, g.doors),
        (vec!["video".to_owned()], vec!["render@1".to_owned()])
    );
    // a person with no tick takes every door away
    b["jobs"] = json!([]);
    b["doors"] = json!([]);
    let g = room_grant("scout", &[a, b]).unwrap();
    assert!(g.jobs.is_empty() && g.doors.is_empty());
}

#[test]
fn empty_basis_refuses() {
    assert_eq!(room_grant("scout", &[]), Err(Refusal::NoBasis));
}

#[test]
fn one_bad_answer_refuses_all() {
    let ok = guest("a", "default", &[], &[], &[], &[], &[]);
    for bad in [
        json!({"person": "b", "allowed": false, "why": "revoked"}),
        json!({"person": "b", "allowed": true, "held": true, "mode": "default"}),
        json!({"person": "b", "mode": "default"}),
        json!("not an object"),
        json!(null),
        guest("b", "plan", &[], &[], &[], &[], &[]),
    ] {
        assert!(
            room_grant("scout", &[ok.clone(), bad.clone()]).is_err(),
            "{bad}"
        );
        assert!(room_grant("scout", &[bad, ok.clone()]).is_err());
    }
}

#[test]
fn free_shell_is_never_the_meet() {
    for m in ["bypassPermissions", "auto"] {
        let mut a = guest("a", m, &[], &[], &[], &[], &[]);
        a["trusted"] = json!(true);
        let g = room_grant("scout", &[a.clone()]).unwrap();
        assert_eq!(g.mode, "acceptEdits");
        assert!(g.trusted);
    }
}

#[test]
fn trusted_is_and() {
    let mut a = guest("a", "default", &[], &["h"], &["/p"], &[], &["a.com"]);
    a["trusted"] = json!(true);
    let b = guest("b", "default", &[], &["h"], &["/p"], &[], &["a.com"]);
    assert!(room_grant("s", &[a.clone()]).unwrap().trusted);
    assert!(!room_grant("s", &[a, b]).unwrap().trusted);
}

#[test]
fn the_owner_is_not_a_room_person() {
    let a = guest("a", "default", &[], &["h"], &["/p"], &[], &["a.com"]);
    let owner = json!({"person": "", "owner": true, "allowed": true, "held": false});
    let named = json!({"person": "kai", "owner": true, "allowed": true, "held": false});
    let mut empty_id = a.clone();
    empty_id["person"] = json!("");
    for bad in [owner, named, empty_id] {
        assert!(room_grant("s", &[a.clone(), bad.clone()]).is_err(), "{bad}");
        assert!(room_grant("s", &[bad]).is_err());
    }
}

#[test]
fn held_must_be_exactly_false() {
    for held in [json!(true), json!(null), json!("false"), json!(0)] {
        let mut a = guest("a", "default", &[], &[], &[], &[], &[]);
        a["held"] = held;
        assert!(room_grant("s", &[a]).is_err());
    }
    let mut a = guest("a", "default", &[], &[], &[], &[], &[]);
    a.as_object_mut().unwrap().remove("held");
    assert!(room_grant("s", &[a]).is_err());
}

#[test]
fn a_missing_or_mistyped_field_refuses() {
    let ok = || guest("a", "default", &["D"], &["h"], &["/p"], &["/w"], &["a.com"]);
    assert!(room_grant("s", &[ok()]).is_ok());
    for k in [
        "mode", "deny", "helpers", "access", "trusted", "jobs", "doors",
    ] {
        let mut a = ok();
        a.as_object_mut().unwrap().remove(k);
        assert!(room_grant("s", &[a]).is_err(), "missing {k}");
    }
    for k in ["read", "write", "domains"] {
        let mut a = ok();
        a["access"].as_object_mut().unwrap().remove(k);
        assert!(room_grant("s", &[a]).is_err(), "missing access.{k}");
    }
    let wrong = [
        ("mode", json!(1)),
        ("mode", json!("")),
        ("deny", json!("D")),
        ("deny", json!(null)),
        ("helpers", json!({})),
        ("access", json!([])),
        ("jobs", json!("j")),
        ("doors", json!(null)),
        ("trusted", json!("true")),
        ("trusted", json!(null)),
    ];
    for (k, v) in wrong {
        let mut a = ok();
        a[k] = v;
        assert!(room_grant("s", &[a]).is_err(), "wrong {k}");
    }
    for k in ["read", "write", "domains"] {
        let mut a = ok();
        a["access"][k] = json!("x");
        assert!(room_grant("s", &[a]).is_err(), "wrong access.{k}");
    }
}

#[test]
fn a_non_string_entry_refuses_instead_of_being_dropped() {
    let mut a = guest("a", "default", &["D"], &["h"], &["/p"], &[], &["a.com"]);
    a["deny"] = json!(["D", 7]);
    assert!(room_grant("s", &[a]).is_err());
    for k in ["read", "write", "domains"] {
        let mut a = guest("a", "default", &[], &[], &[], &[], &[]);
        a["access"][k] = json!([null]);
        assert!(room_grant("s", &[a]).is_err(), "access.{k}");
    }
    let mut a = guest("a", "default", &[], &[], &[], &[], &[]);
    a["helpers"] = json!([["h"]]);
    assert!(room_grant("s", &[a]).is_err());
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
    fn pick(&mut self, from: &[&str], max: usize) -> Vec<String> {
        let mut v: Vec<String> = (0..self.next(max + 1))
            .map(|_| from[self.next(from.len())].to_owned())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

const PATHS: [&str; 7] = ["/p", "/p/a", "/p/a/b", "/p/c", "/q", "/q/r", "/pp"];

fn random_answer(r: &mut Rng, i: usize) -> Value {
    let modes = ["default", "acceptEdits", "bypassPermissions", "auto"];
    let v = json!({"person": format!("p{i}"), "owner": false, "allowed": true, "held": false,
        "mode": modes[r.next(4)], "trusted": r.next(2) == 0,
        "deny": r.pick(&["d1", "d2", "d3"], 3), "helpers": r.pick(&["h1", "h2", "h3"], 3),
        "jobs": r.pick(&["j1", "j2", "j3"], 3), "doors": r.pick(&["d1@1", "d2@1", "d3@1"], 3),
        "access": {"read": r.pick(&PATHS, 3), "write": r.pick(&PATHS, 2), "domains": r.pick(&["a.com", "b.com", "c.com"], 3)}});
    v
}

fn list(v: &Value, k: &str) -> Vec<String> {
    strings(v.get(k)).unwrap_or_default()
}

#[test]
fn never_wider_than_any_person_and_order_free() {
    let mut r = Rng(7);
    for _ in 0..2000 {
        let n = 1 + r.next(4);
        let basis: Vec<Value> = (0..n).map(|i| random_answer(&mut r, i)).collect();
        let g = room_grant("s", &basis).unwrap();
        assert!(!FREE_SHELL.contains(&g.mode.as_str()));
        let mut rev = basis.clone();
        rev.reverse();
        assert_eq!(room_grant("s", &rev).unwrap(), g);
        rev.rotate_left(1);
        assert_eq!(room_grant("s", &rev).unwrap(), g);
        for p in &basis {
            assert!(rank(&g.mode).unwrap() <= rank(p["mode"].as_str().unwrap()).unwrap());
            for d in list(p, "deny") {
                assert!(g.deny.contains(&d));
            }
            let helpers = list(p, "helpers");
            assert!(g.helpers.iter().all(|h| helpers.contains(h)));
            assert!(!g.trusted || p["trusted"] == json!(true));
            let access = p.get("access").cloned().unwrap_or(json!({}));
            let domains = list(&access, "domains");
            assert!(g.domains.iter().all(|d| domains.contains(d)));
            // a job or a door only when every person has it (rule 10)
            assert!(g.jobs.iter().all(|j| list(p, "jobs").contains(j)));
            assert!(g.doors.iter().all(|d| list(p, "doors").contains(d)));
            let (pw, pr) = (list(&access, "write"), list(&access, "read"));
            for path in &g.write {
                assert!(held(&pw, &[], path), "write {path} of {basis:?}");
            }
            for path in &g.read {
                assert!(held(&pr, &pw, path), "read {path} of {basis:?}");
            }
        }
        // the meet of one person is that person's own
        if n == 1 {
            assert_eq!(g.helpers, list(&basis[0], "helpers"));
        }
    }
}

#[test]
fn only_a_room_ids_are_room_persons() {
    assert!(is_room_person("room-grp1-9"));
    assert!(!is_room_person("sam") && !is_room_person("") && !is_room_person("a-room-x"));
}

#[test]
fn the_launch_of_a_room_person_refuses_before_asking_anyone_when_it_has_no_room_or_no_basis_or_a_stranger_asked()
 {
    let ctx = secrets::Ctx::from_process(std::path::Path::new("/nonexistent"));
    // No room named, no people named, or an author who is not one of the people: no launch, and nobody is resolved.
    let no_room = launch_answer(&ctx, "scout", "room-g-1", "", "ann", "");
    assert_eq!(no_room, Err(Refusal::NoBasis));
    let no_people = launch_answer(&ctx, "scout", "room-g-1", "g", " , ", "");
    assert_eq!(no_people, Err(Refusal::NoBasis));
    let stranger = launch_answer(&ctx, "scout", "room-g-1", "g", "ann,ben", "cy");
    assert!(
        matches!(stranger, Err(Refusal::Person { ref person, .. }) if person == "cy"),
        "{stranger:?}"
    );
}

// ---- a seated person who lacks the agent (`resolve --room`'s answer, see access/rules/room.rs)

/// What `resolve --room` says of a seated person who is not on the agent: refused, and the reader answer under `room`.
fn lacking(id: &str, drop: bool) -> Value {
    json!({"person": id, "owner": false, "allowed": false, "held": false, "why": format!("{id} may not use scout"),
           "room": {"granted": false, "drop": drop, "reader": {"preset": "guest", "mode": "default", "deny": [],
               "model": "", "env": {}, "helpers": [], "budget": "", "budget_agent": null, "trusted": false,
               "access": {"read": [], "write": [], "domains": []}, "doors": [], "jobs": []}}})
}

/// The same person with the agent given in this room: allowed, as the reader.
fn given(id: &str) -> Value {
    let mut a = lacking(id, false);
    let reader = a["room"]["reader"].clone();
    a.as_object_mut()
        .unwrap()
        .extend(reader.as_object().unwrap().clone());
    a["allowed"] = json!(true);
    a["room"]["granted"] = json!(true);
    a
}

#[test]
fn the_owners_turn_keeps_their_level_under_keep() {
    // alone with someone who lacks the agent: the owner's level shaped as a room's, never the owner's own answer
    let g = room_grant_in("scout", &[lacking("jas", false)], None).unwrap();
    assert_eq!(g.mode, "acceptEdits");
    assert!(g.trusted && g.env.is_empty() && g.jobs.is_empty() && g.doors.is_empty());
    assert!(g.read.is_empty() && g.write.is_empty() && g.helpers.is_empty());
    // with a person who has the agent, only theirs narrows, and the one who lacks it adds nothing
    let sam = guest(
        "sam",
        "default",
        &["WebFetch"],
        &["h"],
        &["/p"],
        &[],
        &["a.com"],
    );
    let g = room_grant_in("scout", &[lacking("jas", false), sam.clone()], None).unwrap();
    let alone = room_grant("scout", &[sam]).unwrap();
    assert_eq!(
        (g.mode.as_str(), &g.deny, &g.read),
        (alone.mode.as_str(), &alone.deny, &alone.read)
    );
    // no job or door is listed while someone is left out of the meet: a door start asks her too
    assert!(g.jobs.is_empty() && g.doors.is_empty());
    assert!(!alone.jobs.is_empty() && !alone.doors.is_empty());
}

#[test]
fn the_owners_turn_drops_to_theirs_under_drop() {
    let sam = guest(
        "sam",
        "acceptEdits",
        &[],
        &["h"],
        &["/p"],
        &["/p/w"],
        &["a.com"],
    );
    let g = room_grant_in("scout", &[lacking("jas", true), sam], None).unwrap();
    assert_eq!(g.mode, "default");
    assert!(!g.trusted);
    assert!(
        g.read.is_empty() && g.write.is_empty() && g.helpers.is_empty() && g.domains.is_empty()
    );
    assert!(g.jobs.is_empty() && g.doors.is_empty() && g.env.is_empty());
    let g = room_grant_in("scout", &[lacking("jas", true)], None).unwrap();
    assert_eq!((g.mode.as_str(), g.trusted), ("default", false));
}

#[test]
fn her_own_turn_needs_the_grant_and_is_narrowed_with_it() {
    let err = room_grant_in("scout", &[lacking("jas", false)], Some(0)).unwrap_err();
    assert!(
        err.to_string()
            .contains("not given this agent in this room"),
        "{err}"
    );
    // even when someone else who has the agent is seated
    let sam = guest("sam", "acceptEdits", &[], &[], &[], &[], &[]);
    assert!(room_grant_in("scout", &[sam.clone(), lacking("jas", true)], Some(1)).is_err());
    // with the grant: allowed, as the reader, together with the others
    let g = room_grant_in("scout", &[sam.clone(), given("jas")], Some(1)).unwrap();
    assert_eq!((g.mode.as_str(), g.trusted), ("default", false));
    assert!(g.jobs.is_empty() && g.doors.is_empty() && g.read.is_empty());
    // a turn another person started narrows by her reader answer too, whatever the setting
    let g = room_grant_in("scout", &[sam, lacking("jas", false)], Some(0)).unwrap();
    assert_eq!(g.mode, "default");
    // a granted person alone: the reader
    let g = room_grant_in("scout", &[given("jas")], None).unwrap();
    assert_eq!(g.mode, "default");
    // an author past the basis is nobody seated: refused, never read as the owner
    assert!(room_grant_in("scout", &[given("jas")], Some(1)).is_err());
}

/// A home whose auth.json has the owner and `jasmine`, renamed from `jas`, in room `g` with `scout`, which is not hers;
/// `grant` is her grant in the room (kept under her first id), if any.
#[cfg(unix)]
struct Renamed(std::path::PathBuf);

#[cfg(unix)]
impl Renamed {
    fn new(name: &str, grant: Option<Value>) -> Renamed {
        let dir = std::env::temp_dir().join(format!("kith-room-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let role = dir.join("agents/scout/role");
        std::fs::create_dir_all(&role).unwrap();
        std::fs::write(role.join("agent.md"), "---\nname: scout\n---\n").unwrap();
        let mut auth = json!({
            "people": {"kai": {"owner": true, "name": "Kai"}, "jasmine": {"name": "Jasmine", "was": ["jas"]}},
            "members": {}, "profiles": {}, "grants": {}, "env": {}, "presets": {}, "invites": {}, "retired": {},
            "once": {},
        });
        if let Some(g) = grant {
            auth["room_grants"] = json!({"scout": {"g": {"jas": g}}});
        }
        std::fs::write(dir.join("auth.json"), auth.to_string()).unwrap();
        Renamed(dir)
    }

    fn ctx(&self) -> secrets::Ctx {
        secrets::Ctx {
            auth: self.0.join("auth.json"),
            agents: self.0.join("agents"),
            kernel: self.0.join("kernel"),
            person: None,
            now_ms: 1_800_000_000_000.0,
            sandbox: secrets::Sandbox::Fixed(false),
            serve: secrets::ServeDir::Fixed(self.0.join("serve")),
            packages: secrets::Packages::Disk,
        }
    }
}

#[cfg(unix)]
impl Drop for Renamed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// The real kith-auth resolve behind `Renamed` does not run on the windows runner.
#[cfg(unix)]
#[test]
fn her_own_turn_is_found_by_the_id_she_is_seated_under_after_a_rename() {
    // The host seats her and names the author by her first id; `resolve` answers with her current one. Her own turn
    // without the grant is refused, never read as another person's seat (which would run as the reader, with no cap).
    let home = Renamed::new("ungranted", None);
    let err = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "jas").unwrap_err();
    assert!(
        err.to_string()
            .contains("not given this agent in this room"),
        "{err}"
    );
    // given the agent in the room: her turn runs as the reader, held to the limit given with the grant
    let home = Renamed::new("granted", Some(json!({"budget": "5"})));
    let a = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "jas").unwrap();
    assert_eq!(
        (a["mode"].as_str(), a["trusted"].as_bool()),
        (Some("default"), Some(false))
    );
    assert_eq!(
        (a["budget"].as_str(), a["budget_agent"].as_str()),
        (Some("5"), Some("scout"))
    );
}

// The real kith-auth resolve behind `Renamed` does not run on the windows runner.
#[cfg(unix)]
#[test]
fn a_room_author_carries_their_one_monthly_cap_and_the_ids_it_counts_under() {
    // Her cap is on her row (kept through the rename), and the room's answer hands it to the launch with her old id.
    let home = Renamed::new("person-cap", Some(json!({"budget": "5"})));
    let path = home.0.join("auth.json");
    let mut auth: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    auth["people"]["jasmine"]["budget"] = json!("30");
    std::fs::write(&path, auth.to_string()).unwrap();
    let a = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "jas").unwrap();
    assert_eq!(a["person_budget"], "30");
    assert_eq!(a["person_was"], json!(["jasmine", "jas"]));
    // the owner's choice of no limit, or none at all, leaves the keys out (a present null would read as a cap)
    auth["people"]["jasmine"]["budget"] = json!("off");
    std::fs::write(&path, auth.to_string()).unwrap();
    let a = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "jas").unwrap();
    assert!(a.get("person_budget").is_none() && a.get("person_was").is_none());
}

#[test]
fn revoked_held_and_unreadable_people_still_refuse_the_room() {
    let mut revoked = lacking("jas", false);
    revoked.as_object_mut().unwrap().remove("room"); // resolve --room leaves a revoked person's refusal as it is
    revoked["why"] = json!("jas's access was removed");
    for author in [None, Some(0)] {
        assert!(room_grant_in("scout", &[revoked.clone()], author).is_err());
        let mut held = lacking("jas", false);
        held["held"] = json!(true);
        assert!(room_grant_in("scout", &[held], author).is_err());
        let mut broken = lacking("jas", true);
        broken["room"]["reader"] = json!("nope");
        assert!(room_grant_in("scout", &[broken], author).is_err());
    }
}

// ---- `KITH_ROOM_AUTHOR=*`: a scheduled run nobody seated asked for

#[test]
fn nobody_seated_asked_is_never_wider_than_any_seated_persons_turn() {
    let sam = guest("sam", "acceptEdits", &[], &[], &["a", "b"], &[], &["x.com"]);
    let ann = guest("ann", "default", &["t"], &[], &["b", "c"], &[], &[]);
    let nobody = |b: &[Value]| grant_in("scout", b, Asked::Nobody).unwrap();
    let both = nobody(&[sam.clone(), ann.clone()]);
    for author in [0, 1] {
        let theirs = room_grant_in("scout", &[sam.clone(), ann.clone()], Some(author)).unwrap();
        assert!(both.deny.len() >= theirs.deny.len(), "{author}");
    }
    assert_eq!(both.mode, "default");
    assert_eq!(both.deny, ["t"]);
    assert_eq!(both.domains, Vec::<String>::new());
}

#[test]
fn nobody_seated_asked_is_a_seated_persons_grant_when_one_other_asked() {
    // one seat who is given the agent: a turn nobody asked for is that seat's grant, as another's turn is
    let jas = given("jas");
    let g = grant_in("scout", std::slice::from_ref(&jas), Asked::Nobody).unwrap();
    let a = grant_in("scout", &[jas, given("ann")], Asked::Seat(1)).unwrap();
    assert_eq!((g.mode, g.trusted), (a.mode, a.trusted));
}

#[test]
fn nobody_seated_asked_narrows_a_person_who_lacks_the_agent_and_never_skips_them() {
    // the owner's turn under keep skips jas (no narrowing); a scheduled run reads her as the reader
    let owner = room_grant_in("scout", &[lacking("jas", false)], None).unwrap();
    assert_eq!(owner.mode, "acceptEdits");
    let g = grant_in("scout", &[lacking("jas", false)], Asked::Nobody).unwrap();
    assert_eq!((g.mode.as_str(), g.trusted), ("default", false));
    assert!(g.jobs.is_empty() && g.doors.is_empty() && g.read.is_empty() && g.helpers.is_empty());
    // with someone who has the agent, jas still narrows it, whatever the keep/drop setting
    let sam = guest("sam", "acceptEdits", &[], &[], &[], &[], &[]);
    let g = grant_in("scout", &[sam, lacking("jas", false)], Asked::Nobody).unwrap();
    assert_eq!(g.mode, "default");
    // nothing seated is no launch, as for the owner
    assert!(grant_in("scout", &[], Asked::Nobody).is_err());
}

#[test]
fn nobody_seated_asked_still_refuses_revoked_held_and_unreadable_people() {
    let revoked =
        json!({"person": "x", "owner": false, "allowed": false, "held": false, "why": "revoked"});
    let held = json!({"person": "x", "held": true});
    assert!(grant_in("scout", &[revoked], Asked::Nobody).is_err());
    assert!(grant_in("scout", &[held], Asked::Nobody).is_err());
    assert!(grant_in("scout", &[json!("junk")], Asked::Nobody).is_err());
}

#[test]
fn the_star_is_never_a_seat() {
    let ctx = secrets::Ctx::from_process(std::path::Path::new("/nonexistent"));
    let err = launch_answer(&ctx, "scout", "room-g-1", "g", "ann,*", "*").unwrap_err();
    assert!(err.to_string().contains("not a person"), "{err}");
    let err = launch_answer(&ctx, "scout", "room-g-1", "g", "ann", "*").unwrap_err();
    assert!(!err.to_string().contains("not in the room"), "{err}");
}

// The real kith-auth resolve behind `Renamed` does not run on the windows runner.
#[cfg(unix)]
#[test]
fn nobody_seated_asked_spends_no_cap() {
    let home = Renamed::new("star-cap", Some(json!({"budget": "5"})));
    let a = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "*").unwrap();
    assert!(
        a.get("budget").is_none()
            && a.get("person_budget").is_none()
            && a.get("person_was").is_none()
    );
    assert_eq!(a["mode"], "default");
    // her own turn does carry it
    let a = launch_answer(&home.ctx(), "scout", "room-g-1", "g", "jas", "jas").unwrap();
    assert_eq!(a["budget"], "5");
}
