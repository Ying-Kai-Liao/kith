//! The migration driver against a stand-in for kith-auth and the core (a `Fake` that keeps the tables the way the core does:
//! accounts with incarnations, grant rows, retired host profiles, closing marks), and the host's side of the migrated state
//! through the router. Each test names the design's host test (a)-(h) it holds (`o5-design.md`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::api::authority::TEST_VIEW;
use crate::api::devices::Caller;
use crate::api::rig::Rig;
use crate::market::{access, catalog::tests::store, save_connectors, vault};
use std::collections::{BTreeMap, BTreeSet};

/// What the fake core holds.
#[derive(Default)]
struct World {
    /// profile -> var -> the reference kith-auth keeps (`keychain:…` or `op:…`), never a value.
    profiles: BTreeMap<String, BTreeMap<String, String>>,
    incs: BTreeMap<String, String>,
    /// agent (or `agent@person`) -> service -> profiles.
    grants: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    retired: BTreeMap<String, String>,
    closing_services: BTreeSet<String>,
    closing_profiles: BTreeSet<String>,
    revoked: BTreeSet<String>,
    /// The names a service file's `migrating` lists, per service.
    declared: BTreeMap<String, Vec<String>>,
    /// What the copies stored, by (profile, var): the value, or the op reference as `op:…`. For assertions only.
    stored: BTreeMap<(String, String), String>,
    next: u32,
    /// The race: the connector starts closing the moment a `set` arrives.
    close_on_set: bool,
    /// kith-auth refuses an `unset` (the account is being deleted, the Keychain didn't let go).
    refuse_unset: bool,
    /// The race: a Delete of the account finishes between the host's look and its `set`.
    vanish_on_set: bool,
}

#[derive(Default)]
struct Fake {
    world: Mutex<World>,
    /// Names only, as `calls.log` of a real kith-auth would show.
    calls: Mutex<Vec<String>>,
    /// Runs inside `repoint`, before it answers: an edit that lands between m1 and m5.
    on_repoint: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Fake {
    fn with(grants: &[(&str, &str, &str)], declared: &[(&str, &[&str])]) -> Self {
        let f = Self::default();
        {
            let mut w = f.world.locked();
            for (agent, service, profile) in grants {
                w.grants
                    .entry((*agent).to_owned())
                    .or_default()
                    .entry((*service).to_owned())
                    .or_default()
                    .push((*profile).to_owned());
            }
            for (service, names) in declared {
                w.declared.insert((*service).to_owned(), names.iter().map(|n| (*n).to_owned()).collect());
            }
            w.revoked.insert("pat".into());
        }
        f
    }

    fn view(&self) -> Value {
        let w = self.world.locked();
        let grants: BTreeMap<&String, BTreeMap<&String, Value>> = w
            .grants
            .iter()
            .map(|(a, by)| {
                (a, by.iter().map(|(s, p)| (s, if p.len() == 1 { json!(p[0]) } else { json!(p) })).collect())
            })
            .collect();
        json!({
            "people": {"kai": {"owner": true}, "pat": {"revoked": w.revoked.contains("pat")}},
            "grants": grants,
            "profiles": w.profiles,
            "profile_incs": w.incs,
            "retired_profiles": w.retired,
            "closing_profiles": w.closing_profiles.iter().map(|p| (p.clone(), json!(1))).collect::<serde_json::Map<_, _>>(),
            "closing_services": w.closing_services.iter().map(|p| (p.clone(), json!(1))).collect::<serde_json::Map<_, _>>(),
        })
    }

    /// What `removal` does first: mark the connector closing and drop every grant of it.
    fn close(&self, service: &str) {
        let mut w = self.world.locked();
        w.closing_services.insert(service.to_owned());
        for by in w.grants.values_mut() {
            by.remove(service);
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.locked().clone()
    }

    fn row_of(&self, agent: &str, service: &str) -> Vec<String> {
        self.world.locked().grants.get(agent).and_then(|g| g.get(service)).cloned().unwrap_or_default()
    }

    fn stored(&self, profile: &str, var: &str) -> Option<String> {
        self.world.locked().stored.get(&(profile.to_owned(), var.to_owned())).cloned()
    }

    fn has_profile(&self, profile: &str) -> bool {
        self.world.locked().profiles.contains_key(profile)
    }
}

#[allow(clippy::unused_async_trait_impl)] // the stand-in has nothing to wait for
impl Ports for Fake {
    async fn view(&self) -> Result<Value> {
        Ok(self.view())
    }

    async fn set(&self, profile: &str, body: Zeroizing<Vec<u8>>, existing: bool) -> Result<()> {
        let values: serde_json::Map<String, Value> = serde_json::from_slice(&body)?;
        let service = profile.split_once('/').map_or(profile, |(s, _)| s).to_owned();
        let names: Vec<&String> = values.keys().collect();
        self.calls.locked().push(format!(
            "set {profile} {}{}",
            names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(","),
            if existing { " --existing" } else { "" }
        ));
        let mut w = self.world.locked();
        if w.vanish_on_set {
            w.profiles.remove(profile);
        }
        if existing && !w.profiles.contains_key(profile) {
            bail!("refused: {profile} is gone");
        }
        if w.close_on_set {
            w.closing_services.insert(service.clone());
        }
        if w.closing_services.contains(&service) || w.closing_profiles.contains(profile) {
            bail!("refused: {service} is being removed");
        }
        let allowed: Vec<String> = if profile == OP_PROFILE {
            vec![OP_TOKEN_VAR.to_owned()]
        } else if profile == format!("{service}/default") {
            w.declared.get(&service).cloned().unwrap_or_default()
        } else {
            vec![]
        };
        if let Some(n) = values.keys().find(|n| !allowed.contains(n)) {
            bail!("refused: {n} is not a name {service} declares");
        }
        if !w.profiles.contains_key(profile) {
            w.next += 1;
            let inc = format!("{:016x}", u64::from(w.next) * 0x1111);
            w.incs.insert(profile.to_owned(), inc);
        }
        for (var, value) in values {
            let (reference, kept) = match &value {
                Value::Object(o) => {
                    (format!("op:{}", o["op"].as_str().unwrap()), format!("op:{}", o["op"].as_str().unwrap()))
                }
                v => (format!("keychain:{profile}#{var}"), v.as_str().unwrap().to_owned()),
            };
            w.profiles.entry(profile.to_owned()).or_default().insert(var.clone(), reference);
            w.stored.insert((profile.to_owned(), var), kept);
        }
        Ok(())
    }

    async fn unset(&self, profile: &str, vars: &[String]) -> Result<()> {
        self.calls.locked().push(format!("unset {profile} {}", vars.join(",")));
        let mut w = self.world.locked();
        if w.refuse_unset {
            bail!("refused: {profile} is being deleted");
        }
        for var in vars {
            if let Some(refs) = w.profiles.get_mut(profile) {
                refs.remove(var);
            }
            w.stored.remove(&(profile.to_owned(), var.clone()));
        }
        Ok(())
    }

    async fn repoint(&self, service: &str, to_inc: &str) -> Result<()> {
        self.calls.locked().push(format!("repoint {service} {to_inc}"));
        if let Some(hook) = self.on_repoint.locked().take() {
            hook();
        }
        let mut w = self.world.locked();
        let (from, to) = (format!("{service}/host"), format!("{service}/default"));
        if w.closing_services.contains(service) || w.closing_profiles.contains(&to) {
            bail!("refused: {service} is being removed");
        }
        if !w.profiles.contains_key(&to) || w.incs.get(&to).map_or("0", String::as_str) != to_inc {
            bail!("refused: {to} was re-made since its values were written");
        }
        for by in w.grants.values_mut() {
            if let Some(have) = by.get_mut(service) {
                for p in have.iter_mut() {
                    if *p == from {
                        p.clone_from(&to);
                    }
                }
            }
        }
        w.retired.insert(from, to);
        Ok(())
    }
}

fn files() -> Connector {
    Connector {
        id: "files".into(),
        name: "Files".into(),
        description: String::new(),
        registry_name: None,
        command: Some("npx".into()),
        args: vec!["-y".into(), "pkg@1.4.2".into(), "POSITIONALSECRET".into()],
        env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into()), ("UNSET".into(), String::new())]),
        url: None,
        headers: BTreeMap::new(),
        oauth: None,
        secret_args: Some(vec![2]),
        migrated: false,
        migrated_inc: None,
        optional_keys: BTreeSet::new(),
        track: crate::market::Track::default(),
    }
}

fn hosted() -> Connector {
    Connector {
        id: "hosted".into(),
        name: "Hosted".into(),
        command: None,
        args: vec![],
        env: BTreeMap::new(),
        url: Some("https://example.com/mcp".into()),
        headers: BTreeMap::from([("Authorization".into(), "Bearer HEADERSECRET".into())]),
        secret_args: None,
        ..files()
    }
}

const SECRETS: [&str; 3] = ["ENVSECRET", "POSITIONALSECRET", "HEADERSECRET"];

fn world() -> Fake {
    Fake::with(
        &[
            ("house", "files", "files/host"),
            ("house@sam", "files", "files/host"),
            ("house@pat", "files", "files/host"),
            ("gone", "files", "files/host"),
            ("house", "hosted", "hosted/host"),
        ],
        &[("files", &["API_KEY", "ARG_2"]), ("hosted", &["HEADER_AUTHORIZATION"])],
    )
}

/// The installed rows and the world they run in.
fn setup() -> (crate::store::Store, Fake) {
    let (store, _) = store();
    save_connectors(&store, &[files(), hosted()]).unwrap();
    (store, world())
}

/// The same, on a rig's store (a test that needs the host's runtime around it).
async fn rig_setup() -> (Rig, Arc<Fake>) {
    let r = Rig::new().await;
    save_connectors(&r.hub.store, &[files(), hosted()]).unwrap();
    (r, Arc::new(world()))
}

fn row(store: &crate::store::Store, id: &str) -> Connector {
    connectors(store).unwrap().into_iter().find(|c| c.id == id).unwrap()
}

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

fn no_value_in(texts: &[String]) {
    for text in texts {
        for secret in SECRETS {
            assert!(!text.contains(secret), "{secret} is in {text}");
        }
    }
}

fn who(agent: &str, person: &str) -> access::Who {
    access::Who { agent: agent.into(), person: person.into(), profile: String::new() }
}

#[tokio::test]
async fn a_pass_copies_re_points_and_marks_and_the_vault_keeps_its_values() {
    let (store, fake) = setup();
    let done = pass(&store, &fake, &ids(&["files", "hosted"]), None).await;
    assert!(!done.retry);
    for id in ["files", "hosted"] {
        let c = row(&store, id);
        assert!(c.migrated, "{id}");
        assert_eq!(
            c.migrated_inc.as_deref(),
            Some(fake.view()["profile_incs"][format!("{id}/default")].as_str().unwrap())
        );
    }
    // The copy: names the launch gives them, an unset key is not copied, an argument secret is `ARG_<i>`.
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("ENVSECRET"));
    assert_eq!(fake.stored("files/default", "ARG_2").as_deref(), Some("POSITIONALSECRET"));
    assert_eq!(fake.stored("files/default", "UNSET"), None);
    assert_eq!(fake.stored("hosted/default", "HEADER_AUTHORIZATION").as_deref(), Some("Bearer HEADERSECRET"));
    // Every row of the connector moved, a revoked person's and a retired agent's too, and the host profile is retired.
    for agent in ["house", "house@sam", "house@pat", "gone"] {
        assert_eq!(fake.row_of(agent, "files"), ["files/default"], "{agent}");
    }
    assert_eq!(fake.view()["retired_profiles"]["files/host"], "files/default");
    // The vault still holds what an older host would read.
    assert_eq!(row(&store, "files").env["API_KEY"], "ENVSECRET");
    assert_eq!(row(&store, "hosted").headers["Authorization"], "Bearer HEADERSECRET");
    // A second pass has nothing left: no more calls.
    let calls = fake.calls().len();
    assert!(!pass(&store, &fake, &ids(&["files"]), None).await.retry);
    assert_eq!(fake.calls().len(), calls);
    // h: names only in what the stand-in logged.
    no_value_in(&fake.calls());
}

/// The invariant after any crash: each agent that holds the connector either has a row the old path serves with its values
/// (not migrated), or a migrated row whose grant names the default account, which holds every name the launch declares.
fn one_working_path(store: &crate::store::Store, fake: &Fake, id: &str) {
    let c = row(store, id);
    let view = fake.view();
    for agent in ["house", "house@sam", "house@pat", "gone"] {
        let Some(profile) = fake.row_of(agent, id).first().cloned() else { continue };
        if !c.migrated {
            assert!(!c.env.values().chain(c.headers.values()).all(String::is_empty), "{id}: the vault row serves");
            continue;
        }
        assert_eq!(profile, format!("{id}/default"), "{agent}: a migrated row's grants name the account");
        let launch = Launch::of(&c).expect("a migrated row has its launch");
        for name in &launch.secrets {
            assert!(view["profiles"][&profile].get(name).is_some(), "{agent}: {profile} lacks {name}");
        }
    }
}

#[tokio::test]
async fn a_crash_after_any_step_leaves_one_working_path_and_a_rerun_finishes() {
    // design test (a)
    for step in [Step::M1, Step::M2, Step::M3, Step::M4, Step::M5] {
        let (store, fake) = setup();
        let crashed = migrate_one(&store, &fake, "files", Some(step)).await;
        assert!(crashed.unwrap_err().downcast_ref::<Crash>().is_some_and(|c| c.0 == step), "{step:?}");
        one_working_path(&store, &fake, "files");
        let again = migrate_one(&store, &fake, "files", None).await.unwrap();
        assert_eq!(again, if step == Step::M5 { Outcome::Skipped } else { Outcome::Marked }, "{step:?}");
        one_working_path(&store, &fake, "files");
        assert!(row(&store, "files").migrated, "{step:?}");
        for agent in ["house", "house@sam", "house@pat", "gone"] {
            assert_eq!(fake.row_of(agent, "files"), ["files/default"], "{step:?} {agent}");
        }
        no_value_in(&fake.calls());
    }
}

#[tokio::test]
async fn a_remove_between_m1_and_set_leaves_no_account_and_no_grant() {
    // design test (b): the removal's close lands after the precheck, so it is the set that is refused
    let (store, fake) = setup();
    fake.world.locked().close_on_set = true;
    let said = migrate_one(&store, &fake, "files", None).await.unwrap_err();
    assert!(!format!("{said:#}").contains("SECRET"));
    assert!(!fake.has_profile("files/default"), "nothing was written");
    assert!(!row(&store, "files").migrated);
    // And when the close was there before the precheck, the connector is left alone.
    let (store, fake) = setup();
    assert!(migrate_one(&store, &fake, "files", Some(Step::M1)).await.is_err());
    fake.close("files");
    assert_eq!(migrate_one(&store, &fake, "files", None).await.unwrap(), Outcome::Skipped);
    assert!(!fake.has_profile("files/default"));
    assert!(fake.row_of("house", "files").is_empty(), "the close dropped the grants and the driver added none");
    // A removed row (the closure of `removal` ran in between) is gone: nothing to mark.
    update_connectors(&store, |all| {
        all.retain(|c| c.id != "files");
        Ok(())
    })
    .unwrap();
    assert_eq!(migrate_one(&store, &fake, "files", None).await.unwrap(), Outcome::Skipped);
}

#[tokio::test]
async fn an_edit_between_m1_and_m5_stops_the_mark_and_the_next_pass_copies_the_new_value() {
    // design test (c)
    let (r, fake) = rig_setup().await;
    let store = &r.hub.store;
    let hub = r.hub.clone();
    *fake.on_repoint.locked() = Some(Box::new(move || {
        update_connectors(&hub.store, |all| {
            all.iter_mut().find(|c| c.id == "files").unwrap().env.insert("API_KEY".into(), "NEWENVSECRET".into());
            Ok(())
        })
        .unwrap();
    }));
    assert_eq!(migrate_one(store, &*fake, "files", None).await.unwrap(), Outcome::Changed);
    assert!(!row(store, "files").migrated, "no mark on a row that changed");
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("ENVSECRET"));
    assert_eq!(migrate_one(store, &*fake, "files", None).await.unwrap(), Outcome::Marked);
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("NEWENVSECRET"));
    assert!(row(store, "files").migrated);
}

#[tokio::test]
async fn a_revoked_persons_row_is_moved_and_an_undo_resolves_the_default_account() {
    // design test (d)
    let (store, fake) = setup();
    let id = "files";
    assert!(access::decide(&fake.view(), id, &who("house", "pat")).is_err(), "cut off before");
    migrate_one(&store, &fake, id, None).await.unwrap();
    assert!(access::decide(&fake.view(), id, &who("house", "pat")).unwrap_err().contains("access was removed"));
    // The undo: they are a person again.
    fake.world.locked().revoked.clear();
    // The row now names the connector's own `default` slot, which is the owner's sign-in: a guest never holds it
    // (guest-own-connectors), so the undo gives them nothing until they connect their own.
    let said = access::decide(&fake.view(), id, &who("house", "pat")).unwrap_err();
    assert!(said.contains("owner's own sign-in"), "{said}");
    let held = access::decide(&fake.view(), id, &who("house", "")).unwrap();
    assert_eq!(held.profile.as_deref(), Some("files/default"));
    assert_eq!(held.inc.as_deref(), row(&store, id).migrated_inc.as_deref());
}

#[tokio::test]
async fn one_password_references_stay_references_and_arguments_are_copied_literally() {
    // design test (e)
    let (store, _) = store();
    let mut c = files();
    c.env.insert("OP_KEY".into(), "op://vault/item/field".into());
    c.args.push("op://literal/in/arg".into());
    c.secret_args = Some(vec![2, 3]);
    save_connectors(&store, &[c]).unwrap();
    vault::write(&store, OP_SLOT, "OPTOKENSECRET").unwrap();
    let fake = Fake::with(&[("house", "files", "files/host")], &[("files", &["API_KEY", "OP_KEY", "ARG_2", "ARG_3"])]);
    migrate_one(&store, &fake, "files", None).await.unwrap();
    assert_eq!(
        fake.stored("files/default", "OP_KEY").as_deref(),
        Some("op:op://vault/item/field"),
        "a pointer, not a value"
    );
    assert_eq!(fake.stored("files/default", "ARG_3").as_deref(), Some("op://literal/in/arg"), "an argument is literal");
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("ENVSECRET"));
    // The vault's 1Password token went to kith-auth first, because it had none.
    assert_eq!(fake.stored(OP_PROFILE, OP_TOKEN_VAR).as_deref(), Some("OPTOKENSECRET"));
    assert!(fake.calls()[0].starts_with(&format!("set {OP_PROFILE}")), "{:?}", fake.calls());
    // `op` is never run: the driver never resolves a reference (it has no `op` call; the calls are sets and a re-point).
    assert!(fake.calls().iter().all(|c| c.starts_with("set ") || c.starts_with("repoint ")), "{:?}", fake.calls());
}

#[tokio::test]
async fn a_one_password_token_kith_auth_already_has_is_kept() {
    let (store, _) = store();
    let mut c = files();
    c.env.insert("OP_KEY".into(), "op://vault/item/field".into());
    save_connectors(&store, &[c]).unwrap();
    vault::write(&store, OP_SLOT, "VAULTTOKEN").unwrap();
    let fake = Fake::with(&[("house", "files", "files/host")], &[("files", &["API_KEY", "OP_KEY", "ARG_2"])]);
    fake.world
        .locked()
        .profiles
        .insert(OP_PROFILE.into(), BTreeMap::from([(OP_TOKEN_VAR.into(), "keychain:x".into())]));
    migrate_one(&store, &fake, "files", None).await.unwrap();
    assert_eq!(fake.stored(OP_PROFILE, OP_TOKEN_VAR), None, "kith-auth's own token stands");
}

#[tokio::test]
async fn a_value_kith_auth_would_refuse_leaves_the_connector_on_the_old_path() {
    let (store, _) = store();
    let mut c = files();
    c.env.insert("OP_KEY".into(), "op://vault/item with spaces/field".into());
    save_connectors(&store, &[c]).unwrap();
    let fake = Fake::with(&[("house", "files", "files/host")], &[("files", &["API_KEY", "OP_KEY", "ARG_2"])]);
    assert_eq!(migrate_one(&store, &fake, "files", None).await.unwrap(), Outcome::Skipped);
    assert!(fake.calls().is_empty() && !row(&store, "files").migrated);
}

#[tokio::test]
async fn only_a_row_that_would_have_a_launch_is_marked() {
    // no marks: never a candidate, never marked
    let (store, _) = store();
    let mut c = files();
    c.secret_args = None;
    save_connectors(&store, &[c]).unwrap();
    let fake = Fake::with(&[("house", "files", "files/host")], &[("files", &["API_KEY"])]);
    assert_eq!(migrate_one(&store, &fake, "files", None).await.unwrap(), Outcome::Skipped);
    assert_eq!(fake.calls(), Vec::<String>::new());
    let entries = catalog::entries(&store).unwrap();
    assert!(!entries.iter().any(is_candidate), "no `migrating` names, so the driver is never woken for it");
    // a sign-in connector and a keyless one are out too
    let mut signed = hosted();
    signed.oauth = Some(crate::market::oauth::OAuth::default());
    let mut keyless = hosted();
    keyless.id = "keyless".into();
    keyless.headers.clear();
    save_connectors(&store, &[signed, keyless]).unwrap();
    let entries = catalog::entries(&store).unwrap();
    assert!(!entries.iter().any(is_candidate));
}

#[test]
fn the_catalog_and_the_mirror_carry_the_names_a_migration_will_copy_and_never_a_value() {
    // MUST 1
    let mut c = files();
    let entry = Entry::from(&c);
    assert_eq!(entry.migrating, ["API_KEY", "ARG_2"]);
    assert!(is_candidate(&entry));
    let text = serde_json::to_string(&entry).unwrap();
    no_value_in(&[text]);
    // an old-shape row (no `migrating`) loads
    let mut v = serde_json::to_value(&entry).unwrap();
    v.as_object_mut().unwrap().remove("migrating");
    assert_eq!(serde_json::from_value::<Entry>(v).unwrap().migrating, Vec::<String>::new());
    c.migrated = true;
    assert!(Entry::from(&c).migrating.is_empty(), "migrated: nothing left to move");
}

#[test]
fn an_old_shape_row_round_trips_and_a_downgrade_keeps_the_values() {
    // design test (g)
    let old = json!({"id": "files", "name": "Files", "command": "npx", "args": ["-y"], "env": {"API_KEY": "ENVSECRET"},
                     "secretArgs": [], "migrated": false});
    let c: Connector = serde_json::from_value(old).unwrap();
    assert!(!c.migrated && c.migrated_inc.is_none());
    let mut marked = c.clone();
    marked.migrated = true;
    marked.migrated_inc = Some("0".into());
    let text = serde_json::to_string(&marked).unwrap();
    assert_eq!(serde_json::from_str::<Connector>(&text).unwrap(), marked);
    // An older host reads the row without the two fields: the values are all still there.
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v.as_object_mut().unwrap().remove("migrated");
    v.as_object_mut().unwrap().remove("migratedInc");
    let back: Connector = serde_json::from_value(v).unwrap();
    assert_eq!(back.env, c.env);
    assert_eq!(back.args, c.args);
}

// MARK: the host's side of a migrated row, through the router

/// A rig whose host reads `view` as the core's tables; the pin is let go when it is.
struct Pinned(Rig);

impl Pinned {
    async fn new(view: &Value) -> Self {
        let r = Rig::new().await;
        *TEST_VIEW.lock().unwrap() = Some(Ok(view.clone()));
        Self(r)
    }

    fn pin(view: &Value) {
        *TEST_VIEW.lock().unwrap() = Some(Ok(view.clone()));
    }

    async fn call(&self, method: &str, b: Value) -> Result<Value> {
        crate::api::dispatch(&self.0.hub, &Caller::Local, method, b).await
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        *TEST_VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn migrated(mut c: Connector, inc: &str) -> Connector {
    c.migrated = true;
    c.migrated_inc = Some(inc.to_owned());
    c
}

fn tables(profile: &str, inc: Option<&str>) -> Value {
    let mut view = json!({"people": {"kai": {"owner": true}}, "grants": {"house": {}}, "profile_incs": {},
                          "closing_profiles": {}, "closing_services": {}});
    let id = profile.split('/').next().unwrap();
    view["grants"]["house"][id] = json!(profile);
    if let Some(inc) = inc {
        view["profile_incs"][profile] = json!(inc);
    }
    view
}

#[tokio::test]
async fn an_old_form_start_of_a_migrated_row_gets_the_launch_and_no_value() {
    // MUST 4, environment first (the launch part)
    let p = Pinned::new(&tables("files/default", Some("ab12"))).await;
    save_connectors(&p.0.hub.store, &[migrated(files(), "ab12")]).unwrap();
    let out = p.call("connectorRuntime", json!({"id": "files", "agent": "house"})).await.unwrap();
    assert_eq!(out["command"], "npx");
    assert_eq!(out["args"], json!(["-y", "pkg@1.4.2", "${ARG_2}"]));
    assert_eq!(out["secrets"], json!(["API_KEY", "ARG_2"]));
    assert_eq!(out["env"], json!({}));
    no_value_in(&[out.to_string()]);
}

#[tokio::test]
async fn the_vault_is_served_to_the_migrated_account_at_its_incarnation_and_to_no_other() {
    // design test (f)
    let p = Pinned::new(&tables("files/default", Some("ab12"))).await;
    save_connectors(&p.0.hub.store, &[migrated(files(), "ab12"), migrated(hosted(), "ab12")]).unwrap();
    let ask = json!({"id": "files", "agent": "house", "vault": true});
    let served = p.call("connectorRuntime", ask.clone()).await.unwrap();
    assert_eq!(served["env"]["API_KEY"], "ENVSECRET");
    assert_eq!(served["args"], json!(["-y", "pkg@1.4.2", "POSITIONALSECRET"]));
    // The same name made again (a new incarnation), another account, and a grant that is gone are refused.
    Pinned::pin(&tables("files/default", Some("cd34")));
    let said = p.call("connectorRuntime", ask.clone()).await.unwrap_err().to_string();
    assert!(said.contains("start the agent again") && !said.contains("SECRET"), "{said}");
    Pinned::pin(&tables("files/work", Some("ab12")));
    let said = p.call("connectorRuntime", ask.clone()).await.unwrap_err().to_string();
    assert!(said.contains("start the agent again"), "{said}");
    Pinned::pin(&tables("files/host", None));
    assert!(p.call("connectorRuntime", ask.clone()).await.is_err());
    // The owner's terminal holds no grant: nothing to serve it from.
    assert!(p.call("connectorRuntime", json!({"id": "files", "vault": true})).await.is_err());
    // An old profile reads as the incarnation "0".
    save_connectors(&p.0.hub.store, &[migrated(files(), "0"), migrated(hosted(), "ab12")]).unwrap();
    Pinned::pin(&tables("files/default", None));
    assert!(p.call("connectorRuntime", ask).await.is_ok());
    // The remote: no header from the host by default, which variable each header reads; the vault's by the same rule.
    Pinned::pin(&tables("hosted/default", Some("ab12")));
    let target = p.call("connectorTarget", json!({"id": "hosted", "agent": "house"})).await.unwrap();
    assert_eq!(target["headers"], json!({}));
    assert_eq!(target["headerEnv"], json!({"Authorization": "HEADER_AUTHORIZATION"}));
    no_value_in(&[target.to_string()]);
    let ask = json!({"id": "hosted", "agent": "house", "vault": true});
    let target = p.call("connectorTarget", ask.clone()).await.unwrap();
    assert_eq!(target["headers"]["Authorization"], "Bearer HEADERSECRET");
    Pinned::pin(&tables("hosted/default", Some("cd34")));
    assert!(p.call("connectorTarget", ask).await.unwrap_err().to_string().contains("start the agent again"));
}

#[tokio::test]
async fn a_row_that_is_not_migrated_is_served_as_ever() {
    let p = Pinned::new(&tables("files/host", None)).await;
    save_connectors(&p.0.hub.store, &[files()]).unwrap();
    let out = p.call("connectorRuntime", json!({"id": "files", "agent": "house"})).await.unwrap();
    assert_eq!(out["env"]["API_KEY"], "ENVSECRET");
    assert_eq!(out["args"], json!(["-y", "pkg@1.4.2", "POSITIONALSECRET"]));
    assert!(out.get("secrets").is_none());
}

// MARK: edits and updates after the mark

#[tokio::test]
async fn an_edit_of_a_migrated_row_writes_the_account_first_and_a_refused_write_changes_nothing() {
    // MUST 5
    let (r, fake) = rig_setup().await;
    migrate_one(&r.hub.store, &*fake, "files", None).await.unwrap();
    let edit = |fields: Value| {
        let (hub, fake, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
        let fields = fields.as_object().unwrap().clone();
        async move {
            tokio::task::spawn_blocking(move || {
                super::super::credentials::edit_with(&hub.store, &handle, &*fake, "files", &fields)
            })
            .await
            .unwrap()
        }
    };
    // The account refuses (the connector is closing): the vault is untouched.
    fake.world.locked().close_on_set = true;
    let said = edit(json!({"API_KEY": "EDITEDSECRET"})).await.unwrap_err();
    assert!(!format!("{said:#}").contains("EDITEDSECRET"));
    assert_eq!(row(&r.hub.store, "files").env["API_KEY"], "ENVSECRET");
    {
        let mut w = fake.world.locked();
        w.close_on_set = false;
        w.closing_services.clear();
    }
    edit(json!({"API_KEY": "EDITEDSECRET"})).await.unwrap();
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("EDITEDSECRET"));
    assert_eq!(row(&r.hub.store, "files").env["API_KEY"], "EDITEDSECRET");
    // A key that was empty when the keys moved is added as an optional name, not refused (the O5K tests below).
}

#[tokio::test]
async fn deleting_a_key_of_a_migrated_row_clears_the_vault_then_removes_it_from_the_account() {
    let (r, fake) = rig_setup().await;
    migrate_one(&r.hub.store, &*fake, "files", None).await.unwrap();
    assert!(fake.stored("files/default", "API_KEY").is_some());
    let edit = |fields: Value| {
        let (hub, fake, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
        let fields = fields.as_object().unwrap().clone();
        async move {
            tokio::task::spawn_blocking(move || {
                super::super::credentials::edit_with(&hub.store, &handle, &*fake, "files", &fields)
            })
            .await
            .unwrap()
        }
    };
    // The vault is cleared and committed, then the account loses the key; no `set` carries an empty value.
    let before = fake.calls().len();
    edit(json!({"API_KEY": ""})).await.unwrap();
    assert_eq!(fake.calls()[before..], ["unset files/default API_KEY".to_owned()]);
    assert_eq!(fake.stored("files/default", "API_KEY"), None);
    assert!(!fake.world.locked().profiles["files/default"].contains_key("API_KEY"));
    assert_eq!(row(&r.hub.store, "files").env["API_KEY"], "");
    // A second delete (a key the account no longer holds) and a delete of a key that was empty when the keys moved have
    // nothing to remove: no call, no refusal.
    let before = fake.calls().len();
    edit(json!({"API_KEY": ""})).await.unwrap();
    edit(json!({"UNSET": ""})).await.unwrap();
    assert_eq!(fake.calls().len(), before);
}

#[tokio::test]
async fn a_refused_removal_leaves_an_orphan_not_a_failed_edit_and_a_refilled_field_keeps_its_key() {
    let (r, fake) = rig_setup().await;
    migrate_one(&r.hub.store, &*fake, "files", None).await.unwrap();
    let (hub, f, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    let fields = json!({"API_KEY": ""}).as_object().unwrap().clone();
    // The account refuses the removal: the vault commit stands (the launch no longer names the key), the key is an orphan.
    fake.world.locked().refuse_unset = true;
    tokio::task::spawn_blocking(move || {
        super::super::credentials::edit_with(&hub.store, &handle, &*f, "files", &fields)
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(row(&r.hub.store, "files").env["API_KEY"], "");
    assert_eq!(fake.calls().last().unwrap(), "unset files/default API_KEY");
    assert!(fake.stored("files/default", "API_KEY").is_some());
    // A field refilled between the vault commit and the removal keeps its key: the removal is skipped.
    fake.world.locked().refuse_unset = false;
    let mut c = row(&r.hub.store, "files");
    c.env.insert("API_KEY".into(), "REFILLED".into());
    save_connectors(&r.hub.store, &[c]).unwrap();
    let before = fake.calls().len();
    let (hub, f, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    tokio::task::spawn_blocking(move || {
        super::super::credentials::finish_deletes(&hub.store, &handle, &*f, "files", &["API_KEY".to_owned()])
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fake.calls().len(), before, "no unset for a refilled field");
}

#[tokio::test]
async fn an_edit_that_sets_one_key_and_deletes_another_does_both_set_first() {
    let (r, fake) = rig_setup().await;
    // a second declared key, so one edit can carry a value and a Delete
    let mut two = files();
    two.env.insert("OTHER_KEY".into(), "OTHERSECRET".into());
    save_connectors(&r.hub.store, &[two]).unwrap();
    fake.world.locked().declared.insert("files".into(), vec!["API_KEY".into(), "OTHER_KEY".into(), "ARG_2".into()]);
    migrate_one(&r.hub.store, &*fake, "files", None).await.unwrap();
    let (hub, f, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    let fields = json!({"API_KEY": "EDITEDSECRET", "OTHER_KEY": ""}).as_object().unwrap().clone();
    let before = fake.calls().len();
    tokio::task::spawn_blocking(move || {
        super::super::credentials::edit_with(&hub.store, &handle, &*f, "files", &fields)
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        fake.calls()[before..],
        ["set files/default API_KEY --existing".to_owned(), "unset files/default OTHER_KEY".to_owned()]
    );
    assert_eq!(fake.stored("files/default", "API_KEY").as_deref(), Some("EDITEDSECRET"));
    assert_eq!(fake.stored("files/default", "OTHER_KEY"), None);
}

#[tokio::test]
async fn an_edit_of_a_row_that_is_not_migrated_goes_to_the_vault_alone() {
    let (r, fake) = rig_setup().await;
    let (hub, f, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    let fields = json!({"API_KEY": "EDITEDSECRET"}).as_object().unwrap().clone();
    tokio::task::spawn_blocking(move || {
        super::super::credentials::edit_with(&hub.store, &handle, &*f, "files", &fields)
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fake.calls(), Vec::<String>::new());
    assert_eq!(row(&r.hub.store, "files").env["API_KEY"], "EDITEDSECRET");
}

#[test]
fn an_update_that_would_need_a_key_the_account_lacks_is_not_applied() {
    // MUST 6
    let before = migrated(files(), "ab12");
    let mut candidate = before.clone();
    assert_eq!(super::super::updates::missing_keys(&before, &candidate), None);
    candidate.env.insert("NEW_KEY".into(), "x".into());
    let why = super::super::updates::missing_keys(&before, &candidate).unwrap();
    assert!(why.contains("NEW_KEY") && !why.contains("ENVSECRET"), "{why}");
    // A row that is not migrated has no account to lack anything.
    assert_eq!(super::super::updates::missing_keys(&files(), &candidate), None);
}

// MARK: a key that was empty when the keys moved (O5K)

async fn edit_row(r: &Rig, fake: &Arc<Fake>, id: &'static str, fields: Value) -> Result<()> {
    let (hub, fake, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    let fields = fields.as_object().unwrap().clone();
    tokio::task::spawn_blocking(move || super::super::credentials::edit_with(&hub.store, &handle, &*fake, id, &fields))
        .await
        .unwrap()
}

/// The service file lists `UNSET` (empty when the keys moved) as `addable`, which is what lets kith-auth's `set` take it.
async fn migrated_with_addable() -> (Rig, Arc<Fake>) {
    let (r, fake) = rig_setup().await;
    migrate_one(&r.hub.store, &*fake, "files", None).await.unwrap();
    fake.world.locked().declared.get_mut("files").unwrap().push("UNSET".into());
    (r, fake)
}

fn launch_of(store: &crate::store::Store, id: &str) -> Launch {
    Launch::of(&row(store, id)).unwrap()
}

#[tokio::test]
async fn setting_an_empty_key_makes_it_optional_writes_the_account_first_and_never_grows_secrets() {
    // O5K tests (a), (c) and (j) with the stand-in; the real kith-auth row is kernel/tests/kith-auth-secret-check
    let (r, fake) = migrated_with_addable().await;
    let before = launch_of(&r.hub.store, "files");
    assert_eq!(
        (before.secrets.as_slice(), before.addable.as_slice()),
        (&["API_KEY".to_owned(), "ARG_2".to_owned()][..], &["UNSET".to_owned()][..])
    );
    let n = fake.calls().len();
    edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap();
    assert_eq!(fake.calls()[n..], ["set files/default UNSET --existing".to_owned()]);
    let c = row(&r.hub.store, "files");
    assert!(c.optional_keys.contains("UNSET") && c.env["UNSET"] == "LATESECRET");
    let now = launch_of(&r.hub.store, "files");
    assert_eq!(now.secrets, before.secrets, "the launch's required names did not grow");
    assert_eq!(now.optional, ["UNSET"]);
    assert_eq!(now.addable, Vec::<String>::new());
    assert_eq!(fake.stored("files/default", "UNSET").as_deref(), Some("LATESECRET"));
    // (c) the value of an optional key is edited: the account, then the vault, and the key stays optional
    edit_row(&r, &fake, "files", json!({"UNSET": "LATERSECRET"})).await.unwrap();
    assert_eq!(fake.calls().last().unwrap(), "set files/default UNSET --existing");
    assert_eq!(fake.stored("files/default", "UNSET").as_deref(), Some("LATERSECRET"));
    assert_eq!(row(&r.hub.store, "files").env["UNSET"], "LATERSECRET");
    assert_eq!(launch_of(&r.hub.store, "files").optional, ["UNSET"]);
    // an edit of a required key stays required
    edit_row(&r, &fake, "files", json!({"API_KEY": "EDITEDSECRET"})).await.unwrap();
    assert!(!row(&r.hub.store, "files").optional_keys.contains("API_KEY"));
    assert_eq!(launch_of(&r.hub.store, "files").secrets, before.secrets);
    // (j) names only in what the stand-in logged
    for call in fake.calls() {
        assert!(
            !call.contains("LATESECRET") && !call.contains("LATERSECRET") && !call.contains("EDITEDSECRET"),
            "{call}"
        );
    }
}

#[tokio::test]
async fn the_add_is_refused_without_an_account_and_the_vault_is_left_alone() {
    // O5K test (b)
    let (r, fake) = migrated_with_addable().await;
    let n = fake.calls().len();
    let untouched = |why: &str| {
        let c = row(&r.hub.store, "files");
        assert_eq!(c.env["UNSET"], "", "{why}");
        assert!(c.optional_keys.is_empty(), "{why}");
        assert_eq!(c.env["API_KEY"], "ENVSECRET", "{why}");
    };
    // the account is not in the core's view
    let kept = fake.world.locked().profiles.remove("files/default").unwrap();
    let said = edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap_err();
    assert!(format!("{said:#}").contains("account is gone; add the connector again"), "{said:#}");
    assert!(!format!("{said:#}").contains("LATESECRET"));
    untouched("no account");
    assert_eq!(fake.calls().len(), n, "no set was tried");
    // a value edit of a required key is refused the same way
    edit_row(&r, &fake, "files", json!({"API_KEY": "EDITEDSECRET"})).await.unwrap_err();
    untouched("no account, a required key");
    fake.world.locked().profiles.insert("files/default".into(), kept);
    // the account is being deleted
    fake.world.locked().closing_profiles.insert("files/default".into());
    let said = edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap_err();
    assert!(format!("{said:#}").contains("account is gone"), "{said:#}");
    untouched("closing");
    fake.world.locked().closing_profiles.clear();
    // the account is deleted between the look and the write: kith-auth's `--existing` refuses, and the vault is untouched
    fake.world.locked().vanish_on_set = true;
    let said = edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap_err();
    assert!(!format!("{said:#}").contains("LATESECRET"));
    assert_eq!(fake.calls().last().unwrap(), "set files/default UNSET --existing");
    untouched("the account went in between");
    assert!(!fake.has_profile("files/default"), "and `--existing` did not make it again");
}

#[tokio::test]
async fn deleting_an_optional_key_clears_the_vault_first_and_a_lost_removal_or_a_refill_is_safe() {
    // O5K test (d)
    let (r, fake) = migrated_with_addable().await;
    edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap();
    let n = fake.calls().len();
    edit_row(&r, &fake, "files", json!({"UNSET": ""})).await.unwrap();
    assert_eq!(
        fake.calls()[n..],
        ["unset files/default UNSET".to_owned()],
        "an optional key is taken out of the account"
    );
    assert_eq!(fake.stored("files/default", "UNSET"), None);
    let now = launch_of(&r.hub.store, "files");
    assert!(now.optional.is_empty() && now.addable == ["UNSET"], "the file lists it as addable again");
    // adding it again: optional again, the required names still as they were
    edit_row(&r, &fake, "files", json!({"UNSET": "LATESECRET"})).await.unwrap();
    assert_eq!(launch_of(&r.hub.store, "files").optional, ["UNSET"]);
    // a failing removal leaves the vault cleared and the item an orphan nothing lists
    fake.world.locked().refuse_unset = true;
    edit_row(&r, &fake, "files", json!({"UNSET": ""})).await.unwrap();
    assert_eq!(row(&r.hub.store, "files").env["UNSET"], "");
    assert_eq!(launch_of(&r.hub.store, "files").optional, Vec::<String>::new());
    assert!(fake.stored("files/default", "UNSET").is_some());
    // a re-add between the two closures: the clean-up is skipped
    fake.world.locked().refuse_unset = false;
    let mut c = row(&r.hub.store, "files");
    c.env.insert("UNSET".into(), "REFILLED".into());
    save_connectors(&r.hub.store, &[c]).unwrap();
    let before = fake.calls().len();
    let (hub, f, handle) = (r.hub.clone(), fake.clone(), tokio::runtime::Handle::current());
    tokio::task::spawn_blocking(move || {
        super::super::credentials::finish_deletes(&hub.store, &handle, &*f, "files", &["UNSET".to_owned()])
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fake.calls().len(), before);
    // a key that was required and is deleted, then set again, comes back optional: the file never asks for it again
    edit_row(&r, &fake, "files", json!({"API_KEY": ""})).await.unwrap();
    assert_eq!(launch_of(&r.hub.store, "files").secrets, ["ARG_2"]);
    edit_row(&r, &fake, "files", json!({"API_KEY": "BACKSECRET"})).await.unwrap();
    let now = launch_of(&r.hub.store, "files");
    assert_eq!(now.secrets, ["ARG_2"]);
    assert!(now.optional.contains(&"API_KEY".to_owned()));
}

#[test]
fn an_update_does_not_fail_because_of_an_optional_name_and_still_fails_for_a_new_required_one() {
    // O5K test (e)
    let mut before = migrated(files(), "ab12");
    before.env.insert("LATE_KEY".into(), "LATESECRET".into());
    before.optional_keys.insert("LATE_KEY".into());
    let mut candidate = before.clone();
    assert_eq!(super::super::updates::missing_keys(&before, &candidate), None, "an optional name is not required");
    candidate.env.insert("NEW_KEY".into(), "x".into());
    let why = super::super::updates::missing_keys(&before, &candidate).unwrap();
    assert!(why.contains("NEW_KEY") && !why.contains("LATE_KEY"), "{why}");
}

fn keyed_remote() -> Connector {
    let mut c = hosted();
    c.headers.insert("X-Api-Key".into(), String::new());
    c
}

#[tokio::test]
async fn a_header_added_after_the_move_is_optional_and_the_host_names_it_apart_from_the_required_ones() {
    // O5K test (f), the host's part; the proxy's part is in mcp.rs
    let r = Rig::new().await;
    save_connectors(&r.hub.store, &[keyed_remote()]).unwrap();
    let fake = Arc::new(world());
    migrate_one(&r.hub.store, &*fake, "hosted", None).await.unwrap();
    fake.world.locked().declared.get_mut("hosted").unwrap().push("HEADER_X_API_KEY".into());
    edit_row(&r, &fake, "hosted", json!({"X-Api-Key": "LATEHEADER"})).await.unwrap();
    assert_eq!(fake.calls().last().unwrap(), "set hosted/default HEADER_X_API_KEY --existing");
    let c = row(&r.hub.store, "hosted");
    assert!(c.optional_keys.contains("X-Api-Key"));
    let l = launch_of(&r.hub.store, "hosted");
    assert_eq!(l.secrets, ["HEADER_AUTHORIZATION"]);
    assert_eq!(l.optional, ["HEADER_X_API_KEY"]);
    assert_eq!(l.optional_headers["X-Api-Key"], "HEADER_X_API_KEY");
    // what the proxy is told: required headers and optional ones apart, no value
    let p = Pinned(r); // the rig is one per test: pin the view on it, never make a second
    Pinned::pin(&tables("hosted/default", c.migrated_inc.as_deref()));
    let target = p.call("connectorTarget", json!({"id": "hosted", "agent": "house"})).await.unwrap();
    assert_eq!(target["headers"], json!({}));
    assert_eq!(target["headerEnv"], json!({"Authorization": "HEADER_AUTHORIZATION"}));
    assert_eq!(target["headerEnvOptional"], json!({"X-Api-Key": "HEADER_X_API_KEY"}));
    assert!(!target.to_string().contains("LATEHEADER") && !target.to_string().contains("HEADERSECRET"));
    // the vault fallback still serves every header of the row, the optional one included, to the migrated account only
    let ask = json!({"id": "hosted", "agent": "house", "vault": true});
    let served = p.call("connectorTarget", ask.clone()).await.unwrap();
    assert_eq!(served["headers"]["X-Api-Key"], "LATEHEADER");
    Pinned::pin(&tables("hosted/work", None));
    assert!(p.call("connectorTarget", ask).await.is_err());
}

// MARK: the real kith-auth call, through a stand-in program that records what it is given

#[cfg(unix)]
#[tokio::test]
async fn the_copy_puts_values_on_stdin_only_and_a_refusal_says_no_value() {
    // design tests (e) and (h) for the real call
    use std::os::unix::fs::PermissionsExt as _;
    let r = Rig::new().await;
    let log = r.dir.join("calls.log");
    let stdin = r.dir.join("stdin.log");
    let stub = r.dir.join("kith-auth-stub");
    let script = "#!/bin/sh\necho \"$@\" >> LOG\ncat >> STDIN\necho \"{\\\"ok\\\":true,\\\"profile\\\":\\\"$2\\\"}\"\n"
        .replace("LOG", &format!("'{}'", log.display()))
        .replace("STDIN", &format!("'{}'", stdin.display()));
    std::fs::write(&stub, script).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(stub);
    let items = vec![
        ("API_KEY".to_owned(), Item::Value(Zeroizing::new("ENVSECRET".into()))),
        ("OP_KEY".to_owned(), Item::Op("op://vault/item/field".into())),
    ];
    AuthPorts.set("files/default", stdin_json(&items), false).await.unwrap();
    let argv = std::fs::read_to_string(&log).unwrap();
    assert_eq!(argv.trim(), "set files/default --stdin-json");
    // a host write after the mark asks for `--existing`, so kith-auth never makes the account
    std::fs::remove_file(&log).unwrap();
    std::fs::remove_file(&stdin).unwrap();
    AuthPorts.set("files/default", stdin_json(&items), true).await.unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "set files/default --stdin-json --existing");
    // the remove names the account and the keys on its argv, never a value
    std::fs::remove_file(&log).unwrap();
    AuthPorts.unset("files/default", &["API_KEY".to_owned(), "OP_KEY".to_owned()]).await.unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "unset files/default API_KEY OP_KEY --json");
    no_value_in(&[argv]);
    let body: Value = serde_json::from_str(std::fs::read_to_string(&stdin).unwrap().trim()).unwrap();
    assert_eq!(body, json!({"API_KEY": "ENVSECRET", "OP_KEY": {"op": "op://vault/item/field"}}));
    // A refusal: the error names the account and no value (kith-auth's own words are never read).
    let failing = r.dir.join("kith-auth-fail");
    std::fs::write(&failing, "#!/bin/sh\ncat >/dev/null\necho 'refused ENVSECRET' >&2\nexit 2\n").unwrap();
    std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755)).unwrap();
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(failing);
    let said = AuthPorts.set("files/default", stdin_json(&items), false).await.unwrap_err();
    assert!(format!("{said:#}").contains("files/default"));
    no_value_in(&[format!("{said:#}")]);
}

#[test]
fn the_repoint_params_are_exactly_what_the_core_reads() {
    assert_eq!(
        repoint_params("files", "ab12"),
        json!({"service": "files", "from": "files/host", "to": "files/default", "toInc": "ab12", "viaSwitch": true})
    );
}

#[test]
fn an_old_form_start_fills_its_arguments_from_the_environment_and_names_what_is_missing() {
    let declared = ["API_KEY".to_owned(), "ARG_2".to_owned()];
    let get = |n: &str| match n {
        "ARG_2" => Some("POSITIONALSECRET".to_owned()),
        "API_KEY" => Some("ENVSECRET".to_owned()),
        _ => None,
    };
    let args = ["-y".to_owned(), "${ARG_2}".to_owned(), "--note=a$${b}".to_owned(), "x-${API_KEY}-y".to_owned()];
    assert_eq!(
        crate::mcp::expand_args(&args, &declared, get).unwrap(),
        ["-y", "POSITIONALSECRET", "--note=a${b}", "x-ENVSECRET-y"]
    );
    let error = crate::mcp::expand_args(&["${OTHER}".to_owned()], &declared, get).unwrap_err().to_string();
    assert!(error.contains("OTHER"), "{error}");
    let error = crate::mcp::expand_args(&["${ARG_2}".to_owned()], &declared, |_| None).unwrap_err().to_string();
    assert!(error.contains("ARG_2") && !error.contains("SECRET"), "{error}");
}

#[tokio::test]
async fn a_session_started_before_the_move_keeps_working_and_gets_the_vault_only_at_the_migrated_account() {
    // design test (f), as `kith-auth exec` sends it: KITH_CONNECTOR_PROFILE=<id>/host
    let old = |extra: Value| {
        let mut b = json!({"id": "files", "agent": "house", "profile": "files/host"});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        b
    };
    // Before the mark (grant still the host profile): served as ever.
    let p = Pinned::new(&tables("files/host", None)).await;
    save_connectors(&p.0.hub.store, &[files()]).unwrap();
    assert_eq!(p.call("connectorRuntime", old(json!({}))).await.unwrap()["env"]["API_KEY"], "ENVSECRET");
    // After the re-point and the mark: the grant is files/default and the host profile is retired to it.
    let mut after = tables("files/default", Some("ab12"));
    after["retired_profiles"] = json!({"files/host": "files/default"});
    Pinned::pin(&after);
    save_connectors(&p.0.hub.store, &[migrated(files(), "ab12")]).unwrap();
    let out = p.call("connectorRuntime", old(json!({}))).await.unwrap();
    assert_eq!(out["env"], json!({}));
    assert_eq!(out["secrets"], json!(["API_KEY", "ARG_2"]));
    let served = p.call("connectorRuntime", old(json!({"vault": true}))).await.unwrap();
    assert_eq!(served["env"]["API_KEY"], "ENVSECRET");
    // Between the re-point and the mark the row is not migrated: the old path still serves the session.
    save_connectors(&p.0.hub.store, &[files()]).unwrap();
    assert!(p.call("connectorRuntime", old(json!({}))).await.is_ok());
    // The same name made again: refused.
    save_connectors(&p.0.hub.store, &[migrated(files(), "ab12")]).unwrap();
    let mut remade = after.clone();
    remade["profile_incs"]["files/default"] = json!("cd34");
    Pinned::pin(&remade);
    let said = p.call("connectorRuntime", old(json!({"vault": true}))).await.unwrap_err().to_string();
    assert!(said.contains("start the agent again"), "{said}");
    // The owner's terminal is told why it has no fallback.
    Pinned::pin(&after);
    let said = p.call("connectorRuntime", json!({"id": "files", "vault": true})).await.unwrap_err().to_string();
    assert!(said.contains("only through an agent's account"), "{said}");
}

#[test]
fn a_row_the_driver_always_skips_names_no_keys() {
    let mut c = files();
    c.env.insert("API_KEY".into(), "bad\0value".into());
    assert!(movable(&c).is_err());
    let names = |c: &Connector| movable(c).map(|(l, _)| l.secrets).unwrap_or_default();
    assert_eq!(names(&c), Vec::<String>::new());
    assert_eq!(names(&files()), vec!["API_KEY", "ARG_2"]);
}

#[test]
fn a_rollback_that_would_not_start_through_the_account_is_refused_and_keeps_the_way_back() {
    let (store, _) = setup();
    let mut c = migrated(files(), "ab12");
    // The earlier version's arguments no longer fit the row's marked positions.
    c.track.previous = Some(crate::market::updates::Previous {
        version: "1.3.0".into(),
        command: c.command.clone(),
        args: vec!["-y".into()],
    });
    save_connectors(&store, &[c]).unwrap();
    let said = crate::market::updates::rollback_connector(&store, "files").unwrap_err().to_string();
    assert!(!said.contains("SECRET"), "{said}");
    assert!(row(&store, "files").track.previous.is_some());
    assert_eq!(row(&store, "files").args[1], "pkg@1.4.2");
}
