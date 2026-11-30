//! The hook id and the key of a job that takes deliveries (`hook_keys.rs`): what `schedule.put` mints, what `schedule.key`
//! and `schedule.hooks` answer, the one key of a hook that names several jobs, and the delivery by hook. Real core.db, real
//! secrets envelope over an in-memory key store. Keys are made at run time and never printed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_kernel::paths::Paths;
use kith_kernel::secrets::{Ctx, Sandbox, ServeDir};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::edit;
use super::hook_keys::{self, hook_of, mint_hook, wants_key};
use super::hooks::{self, key_name};
use super::{TriggerRule, mac_id};
use crate::authority::call::call_with;
use crate::conversations::claims;
use crate::db::Core;
use crate::error::Result;
use crate::layout::Layout;
use crate::secrets::Envelope;
use crate::secrets::keystore::MemoryKeyStore;
use crate::tests::{machine, open_all, paths};

const NOW: i64 = 1_800_000_000_000;
const OTHER_MAC: &str = "00000000000000000000000000000000";

/// A key-shaped value for a test, built at run time.
fn k(c: char) -> String {
    c.to_string().repeat(64)
}

struct Rig {
    _t: TempDir,
    p: Paths,
    core: Core,
    ctx: Ctx,
    store: MemoryKeyStore,
    mac: String,
}

impl Rig {
    fn new() -> Self {
        let (t, m) = machine();
        let mut p = paths(&m);
        p.agents = m.join("agents");
        p.state = m.join("state");
        p.secrets = m.join("secrets");
        for a in ["mel", "ops"] {
            let d = p.agents.join(a).join("role");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("agent.md"), format!("---\nname: {a}\n---\n")).unwrap();
        }
        let mut core = open_all(&Layout::new(&m)).with_folders(&p);
        claims::reconcile(&mut core, &[], &[], i64::MAX, 1).unwrap();
        let store = MemoryKeyStore::default();
        *core.secrets.lock().unwrap() = Some(Envelope::with_store(Box::new(store.clone())));
        let ctx = Ctx {
            auth: m.join("secrets/auth.json"),
            agents: p.agents.clone(),
            kernel: m.join("kernel"),
            person: None,
            now_ms: 1_800_000_000_000.0,
            sandbox: Sandbox::Fixed(false),
            serve: ServeDir::Fixed(m.join("serve")),
            packages: kith_kernel::secrets::Packages::Disk,
        };
        let mac = mac_id(&m).unwrap();
        let mut r = Self {
            _t: t,
            p,
            core,
            ctx,
            store,
            mac,
        };
        call_with(
            &mut r.core,
            &r.ctx,
            "people.addPerson",
            &json!({"id": "kai", "owner": true}),
        )
        .unwrap();
        r
    }

    fn file(&self, agent: &str) -> std::path::PathBuf {
        self.p.agents.join(agent).join("jobs.json")
    }

    fn write_jobs(&self, agent: &str, defs: &Value) {
        std::fs::write(self.file(agent), defs.to_string()).unwrap();
    }

    fn text(&self, agent: &str) -> String {
        std::fs::read_to_string(self.file(agent)).unwrap_or_default()
    }

    fn put(&mut self, params: &Value) -> Value {
        edit::call(&mut self.core, "schedule.put", params, NOW).unwrap()
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value> {
        edit::call(&mut self.core, method, params, NOW)
    }

    fn key(&self, params: &Value) -> Result<Value> {
        hook_keys::call(&self.core, &self.p, "schedule.key", params)
    }

    fn hooks(&self, since: Option<&str>) -> Result<Value> {
        let params = since.map_or_else(|| json!({}), |s| json!({"since": s}));
        hook_keys::call(&self.core, &self.p, "schedule.hooks", &params)
    }

    fn secret(&self, agent: &str, job: &str) -> Option<String> {
        let mut g = self.core.secrets.lock().unwrap();
        g.as_mut()
            .unwrap()
            .get(self.core.conn(), &key_name(agent, job))
            .unwrap()
            .map(|b| String::from_utf8(b.to_vec()).unwrap())
    }

    fn set_secret(&self, agent: &str, job: &str, value: &str) {
        let mut g = self.core.secrets.lock().unwrap();
        g.as_mut()
            .unwrap()
            .put(self.core.conn(), &key_name(agent, job), value.as_bytes())
            .unwrap();
    }

    fn records(&self) -> i64 {
        self.core
            .conn()
            .query_row("SELECT count(*) FROM secret_records", [], |r| r.get(0))
            .unwrap()
    }

    fn n(&self, sql: &str) -> i64 {
        self.core.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// A delivery by hook, as the host hands it over.
    fn fire(&mut self, hook: &str, key: &str, body: &str) -> Value {
        let params = json!({
            "hook": hook,
            "headers": {"authorization": format!("Bearer {key}"), "x-delivery-id": "d-1"},
            "body": body,
            "caller": "cloud",
        });
        hooks::call(&mut self.core, &self.p, &self.ctx, &params, NOW).unwrap()
    }

    /// A routine the import made: `n` delivery jobs `<id>-1..n` that share the hook `<id>`, on this Mac.
    fn imported(&self, agent: &str, id: &str, triggers: &[Value]) {
        let defs: Vec<Value> = triggers
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({"id": format!("{id}-{}", i + 1), "trigger": t, "task": "handle", "mac": self.mac,
                    "routine": {"id": id, "bot": "b1", "trigger": i + 1}})
            })
            .collect();
        self.write_jobs(agent, &Value::Array(defs));
    }
}

fn webhook() -> Value {
    json!({"type": "webhook"})
}

fn github_event() -> Value {
    json!({"type": "event", "source": "github", "event": "pull_request.opened"})
}

// ---- the hook id

#[test]
fn a_hook_is_h_and_26_base32_characters() {
    for _ in 0..50 {
        let h = mint_hook().unwrap();
        assert_eq!(h.len(), 27, "{h}");
        assert!(h.starts_with('h'));
        assert!(
            h[1..]
                .bytes()
                .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)),
            "{h}"
        );
    }
    assert_ne!(mint_hook().unwrap(), mint_hook().unwrap());
}

#[test]
fn an_imported_job_has_its_routine_id_for_a_hook_and_a_cron_job_has_none() {
    let imported =
        json!({"id": "r1-2", "trigger": {"type": "webhook"}, "routine": {"id": "r1", "bot": "b"}});
    assert_eq!(hook_of(&imported).as_deref(), Some("r1"));
    let put = json!({"id": "w", "trigger": {"type": "webhook"}, "hook": "habc"});
    assert_eq!(hook_of(&put).as_deref(), Some("habc"));
    // A stray hook on a job that takes no deliveries means nothing.
    assert_eq!(
        hook_of(&json!({"id": "c", "cron": "0 * * * *", "hook": "habc"})),
        None
    );
    assert_eq!(
        hook_of(&json!({"id": "w", "trigger": {"type": "webhook"}})),
        None
    );
}

#[test]
fn which_calls_need_the_master_key_first() {
    let t = |ty: &str| json!({"trigger": {"type": ty}});
    assert!(wants_key("schedule.key", &json!({})));
    // `schedule.hooks` is polled: the daemon reads the key only when a record exists (any_hook_records).
    assert!(!wants_key("schedule.hooks", &json!({})));
    assert!(wants_key("schedule.put", &t("webhook")));
    assert!(wants_key("schedule.put", &t("event")));
    assert!(!wants_key("schedule.put", &t("interval")));
    assert!(!wants_key("schedule.put", &json!({"cron": "0 * * * *"})));
    assert!(!wants_key("schedule.drop", &json!({})));
}

// ---- put

#[test]
fn put_mints_a_hook_and_a_key_and_a_replace_keeps_both() {
    let mut r = Rig::new();
    let out = r.put(&json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook()}));
    let hook = out["job"]["hook"].as_str().unwrap().to_owned();
    assert_eq!(hook.len(), 27, "{hook}");
    let job: Value = serde_json::from_str(&r.text("mel")).unwrap();
    assert_eq!(job[0]["hook"], hook);
    assert_eq!(job[0]["mac"], r.mac, "a delivery job is this Mac's");
    let key = r.secret("mel", "w").unwrap();
    assert_eq!(key.len(), 64);
    assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
    // Neither the answer nor the file says the key.
    assert!(!out.to_string().contains(&key));
    assert!(!r.text("mel").contains(&key));

    let again = r.put(&json!({"agent": "mel", "id": "w", "task": "changed", "trigger": webhook()}));
    assert_eq!(again["replaced"], true);
    assert_eq!(again["job"]["hook"], hook, "the URL survives an edit");
    assert_eq!(r.secret("mel", "w").unwrap(), key, "so does the key");
    assert_eq!(r.records(), 1);
}

#[test]
fn an_event_trigger_is_put_with_a_hook_too() {
    let mut r = Rig::new();
    let out = r.put(&json!({"agent": "mel", "id": "e", "task": "t", "trigger": github_event()}));
    assert_eq!(out["job"]["trigger"]["type"], "event");
    assert!(out["job"]["hook"].as_str().unwrap().starts_with('h'));
    assert!(r.secret("mel", "e").is_some());
}

#[test]
fn a_job_that_takes_no_deliveries_gets_no_hook_and_no_key() {
    let mut r = Rig::new();
    let out = r.put(&json!({"agent": "mel", "id": "i", "task": "t", "trigger": {"type": "interval", "every": 60}}));
    assert_eq!(out["job"]["hook"], Value::Null);
    assert_eq!(r.records(), 0);
}

#[test]
fn drop_deletes_the_key_and_so_does_a_put_that_ends_the_deliveries() {
    let mut r = Rig::new();
    r.put(&json!({"agent": "mel", "id": "a", "task": "t", "trigger": webhook()}));
    r.put(&json!({"agent": "mel", "id": "b", "task": "t", "trigger": webhook()}));
    assert_eq!(r.records(), 2);
    r.call("schedule.drop", &json!({"agent": "mel", "id": "a"}))
        .unwrap();
    assert_eq!(r.secret("mel", "a"), None);
    assert!(r.secret("mel", "b").is_some());
    let out = r.put(&json!({"agent": "mel", "id": "b", "task": "t", "cron": "0 8 * * *"}));
    assert_eq!(out["job"]["hook"], Value::Null);
    assert_eq!(r.secret("mel", "b"), None);
    assert_eq!(r.records(), 0);
}

#[test]
fn a_person_cant_make_a_delivery_job_or_read_a_key() {
    let mut r = Rig::new();
    let e = r
        .call(
            "schedule.put",
            &json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook(), "person": "sam"}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("owner"), "{e}");
    assert_eq!(r.text("mel"), "");
    assert_eq!(r.records(), 0, "nothing was minted");
    r.put(&json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook()}));
    let e = r
        .key(&json!({"agent": "mel", "id": "w", "person": "sam"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("owner"), "{e}");
}

#[test]
fn a_job_stamped_for_another_mac_is_not_replaced_here() {
    let mut r = Rig::new();
    r.write_jobs(
        "mel",
        &json!([{"id": "w", "trigger": webhook(), "task": "t", "mac": OTHER_MAC, "hook": "hother"}]),
    );
    let e = r
        .call(
            "schedule.put",
            &json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook()}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("another Mac"), "{e}");
    let e = r
        .key(&json!({"agent": "mel", "id": "w"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("another Mac"), "{e}");
}

#[test]
fn keys_never_appear_in_the_job_rows() {
    let mut r = Rig::new();
    let put = r.put(&json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook()}));
    let key = r.secret("mel", "w").unwrap();
    let jobs = crate::schedules::call_with(
        &r.core,
        "schedule.jobs",
        &json!({"agent": "mel"}),
        &TriggerRule,
        NOW,
    )
    .unwrap();
    let show = crate::schedules::call_with(
        &r.core,
        "schedule.show",
        &json!({"agent": "mel", "id": "w"}),
        &TriggerRule,
        NOW,
    )
    .unwrap();
    for v in [&put, &jobs, &show] {
        assert!(!v.to_string().contains(&key), "{v}");
    }
    assert_eq!(jobs["jobs"][0]["hook"], put["job"]["hook"]);
}

// ---- schedule.key

#[test]
fn key_mints_when_missing_and_says_what_it_is() {
    let mut r = Rig::new();
    r.write_jobs(
        "mel",
        &json!([{"id": "w", "trigger": webhook(), "task": "t", "mac": r.mac, "hook": "hfixed"}]),
    );
    let out = r.key(&json!({"agent": "mel", "id": "w"})).unwrap();
    assert_eq!(out["hook"], "hfixed");
    assert_eq!(out["rotated"], false);
    assert_eq!(out["ok"], true);
    assert_eq!(out["key"].as_str().unwrap(), r.secret("mel", "w").unwrap());
    let again = r.key(&json!({"agent": "mel", "id": "w"})).unwrap();
    assert_eq!(again["key"], out["key"]);
    // A job that takes no deliveries has no key.
    r.put(&json!({"agent": "mel", "id": "c", "task": "t", "cron": "0 8 * * *"}));
    assert!(r.key(&json!({"agent": "mel", "id": "c"})).is_err());
    assert!(r.key(&json!({"agent": "mel", "id": "ghost"})).is_err());
}

#[test]
fn jobs_that_share_a_hook_share_one_key_and_a_rotation_writes_them_all() {
    let r = Rig::new();
    r.imported("mel", "r1", &[github_event(), webhook()]);
    // Drifted: each job has a key of its own.
    r.set_secret("mel", "r1-1", &k('a'));
    r.set_secret("mel", "r1-2", &k('b'));
    // Asked through the second job, the first job's key (file order) is the one, and the second is repaired.
    let out = r.key(&json!({"agent": "mel", "id": "r1-2"})).unwrap();
    assert_eq!(out["hook"], "r1");
    assert_eq!(out["key"], k('a'));
    assert_eq!(r.secret("mel", "r1-2").unwrap(), k('a'));
    // A job with no record gets the shared key too.
    r.core
        .conn()
        .execute(
            "DELETE FROM secret_records WHERE name = ?1",
            [key_name("mel", "r1-2")],
        )
        .unwrap();
    assert_eq!(
        r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap()["key"],
        k('a')
    );
    assert_eq!(r.secret("mel", "r1-2").unwrap(), k('a'));

    let rotated = r
        .key(&json!({"agent": "mel", "id": "r1-1", "rotate": true}))
        .unwrap();
    assert_eq!(rotated["rotated"], true);
    assert!(rotated["note"].as_str().unwrap().contains("dropped"));
    let fresh = rotated["key"].as_str().unwrap().to_owned();
    assert_ne!(fresh, k('a'));
    assert_eq!(fresh.len(), 64);
    assert_eq!(r.secret("mel", "r1-1").unwrap(), fresh);
    assert_eq!(r.secret("mel", "r1-2").unwrap(), fresh);
    // Twice: another new key, again for both.
    let again = r
        .key(&json!({"agent": "mel", "id": "r1-2", "rotate": true}))
        .unwrap();
    assert_ne!(again["key"].as_str().unwrap(), fresh);
    assert_eq!(
        r.secret("mel", "r1-1").unwrap(),
        r.secret("mel", "r1-2").unwrap()
    );
}

#[test]
fn the_records_of_a_group_are_written_in_one_transaction() {
    let r = Rig::new();
    let name = key_name("mel", "x");
    let failed: Result<()> = {
        let mut g = r.core.secrets.lock().unwrap();
        let env = g.as_mut().unwrap();
        hook_keys::atomically(r.core.conn(), || {
            env.put(r.core.conn(), &name, b"one")?;
            Err(crate::error::Error::Io("the second write failed".into()))
        })
    };
    assert!(failed.is_err());
    assert_eq!(r.records(), 0, "the first write was rolled back");
}

// ---- schedule.hooks

#[test]
fn hooks_lists_each_hook_once_with_its_key_and_whether_it_is_on() {
    let mut r = Rig::new();
    r.imported("mel", "r1", &[github_event(), webhook()]);
    let key = r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    r.put(&json!({"agent": "ops", "id": "w", "task": "t", "trigger": webhook()}));
    let out = r.hooks(None).unwrap();
    assert_eq!(out["changed"], true);
    let list = out["hooks"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{out}");
    let r1 = list.iter().find(|h| h["id"] == "r1").unwrap();
    assert_eq!(
        (r1["key"].as_str().unwrap(), r1["enabled"].clone()),
        (key.as_str(), json!(true))
    );
    assert_eq!(out["problems"], json!([]));
}

#[test]
fn the_rev_changes_on_a_rotation_and_a_pause_and_since_the_rev_reads_no_key() {
    let mut r = Rig::new();
    r.imported("mel", "r1", &[github_event(), webhook()]);
    r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap();
    let first = r.hooks(None).unwrap();
    let rev = first["rev"].as_str().unwrap().to_owned();
    assert_eq!(rev.len(), 64);

    // Held: a fresh envelope over a key store that cannot be read. The rev is the same, so no key is asked for.
    r.store.set_unreadable(true);
    *r.core.secrets.lock().unwrap() = Some(Envelope::with_store(Box::new(r.store.clone())));
    let held = r.hooks(Some(&rev)).unwrap();
    assert_eq!(held["changed"], false);
    assert_eq!(held["rev"], rev.as_str());
    assert!(held.get("hooks").is_none(), "{held}");
    // Without it the same call needs the key, and the vault is closed: no answer, never an empty list.
    let e = r.hooks(None).unwrap_err().to_string();
    assert!(e.contains("unknown"), "{e}");
    r.store.set_unreadable(false);

    // One of two jobs paused: the hook is still on, nothing to publish.
    r.call(
        "schedule.setPaused",
        &json!({"agent": "mel", "id": "r1-1", "paused": true}),
    )
    .unwrap();
    let one = r.hooks(Some(&rev)).unwrap();
    assert_eq!(one["changed"], false);
    // Both: the hook is off.
    r.call(
        "schedule.setPaused",
        &json!({"agent": "mel", "id": "r1-2", "paused": true}),
    )
    .unwrap();
    let off = r.hooks(Some(&rev)).unwrap();
    assert_eq!(off["changed"], true);
    assert_ne!(off["rev"], rev.as_str());
    assert_eq!(off["hooks"][0]["enabled"], false);
    let off_rev = off["rev"].as_str().unwrap().to_owned();
    // Resumed: the first rev again.
    for j in ["r1-1", "r1-2"] {
        r.call(
            "schedule.setPaused",
            &json!({"agent": "mel", "id": j, "paused": false}),
        )
        .unwrap();
    }
    assert_eq!(r.hooks(None).unwrap()["rev"], rev.as_str());
    // A rotation changes it.
    r.key(&json!({"agent": "mel", "id": "r1-1", "rotate": true}))
        .unwrap();
    let rotated = r.hooks(Some(&off_rev)).unwrap();
    assert_ne!(rotated["rev"], rev.as_str());
    assert_ne!(rotated["rev"], off_rev.as_str());
}

#[test]
fn hooks_says_drift_and_a_missing_key_and_publishes_the_first_jobs_key() {
    let r = Rig::new();
    r.imported("mel", "r1", &[github_event(), webhook()]);
    r.set_secret("mel", "r1-1", &k('a'));
    r.set_secret("mel", "r1-2", &k('b'));
    let out = r.hooks(None).unwrap();
    assert_eq!(out["hooks"][0]["key"], k('a'));
    let problems = out["problems"].to_string();
    assert!(
        problems.contains("r1-2") && problems.contains("different key"),
        "{problems}"
    );
    assert!(!problems.contains(&k('a')) && !problems.contains(&k('b')));
    // The first job has no key: the hook is left out, and the job is named.
    r.core
        .conn()
        .execute(
            "DELETE FROM secret_records WHERE name = ?1",
            [key_name("mel", "r1-1")],
        )
        .unwrap();
    let out = r.hooks(None).unwrap();
    assert_eq!(out["hooks"], json!([]));
    assert!(out["problems"].to_string().contains("r1-1 has no key"));
}

#[test]
fn another_macs_jobs_are_left_out() {
    let r = Rig::new();
    r.write_jobs(
        "mel",
        &json!([
            {"id": "theirs", "trigger": webhook(), "task": "t", "mac": OTHER_MAC, "hook": "hother"},
            {"id": "mine", "trigger": webhook(), "task": "t", "mac": r.mac, "hook": "hmine"},
        ]),
    );
    r.set_secret("mel", "theirs", &k('a'));
    r.set_secret("mel", "mine", &k('b'));
    let out = r.hooks(None).unwrap();
    let ids: Vec<&str> = out["hooks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["hmine"]);
}

#[test]
fn hooks_refuses_rather_than_answer_an_empty_list() {
    let mut r = Rig::new();
    r.put(&json!({"agent": "mel", "id": "w", "task": "t", "trigger": webhook()}));
    // A jobs.json that cannot be read.
    r.write_jobs("ops", &json!("not a list"));
    let e = r.hooks(None).unwrap_err().to_string();
    assert!(e.contains("unknown") && e.contains("ops"), "{e}");
    std::fs::remove_file(r.file("ops")).unwrap();
    assert!(r.hooks(None).is_ok());
    // The agents folder is not mounted.
    std::fs::remove_dir_all(&r.p.agents).unwrap();
    let e = r.hooks(None).unwrap_err().to_string();
    assert!(e.contains("unknown") && e.contains("not mounted"), "{e}");
}

// ---- schedule.fire by hook

#[test]
fn a_delivery_by_hook_tries_the_jobs_it_names_in_file_order() {
    let mut r = Rig::new();
    r.imported("mel", "r1", &[github_event(), webhook()]);
    let key = r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    // The first job wants a GitHub event; this body is plain text, so it ignores it and the second takes it.
    let v = r.fire("r1", &key, r#"{"text":"disk full"}"#);
    assert_eq!(v["outcome"], "fired", "{v}");
    assert_eq!(v["caller"], "cloud");
    assert_eq!(
        r.n("SELECT count(*) FROM sched_fires WHERE job = 'r1-2' AND outcome = 'fired'"),
        1
    );
    assert_eq!(r.n("SELECT count(*) FROM turns"), 1);
    // A wrong key and a hook nobody has answer the same.
    let bad = r.fire("r1", &k('z'), "{}");
    let none = r.fire("hnone", &key, "{}");
    for v in [&bad, &none] {
        assert_eq!(v["outcome"], "refused", "{v}");
        assert_eq!(v["code"], "unauthorized");
    }
}

#[test]
fn a_hook_no_job_matches_is_ignored_when_every_job_ignores_it() {
    let mut r = Rig::new();
    r.imported("mel", "r1", &[github_event()]);
    let key = r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let v = r.fire("r1", &key, r#"{"text":"x"}"#);
    assert_eq!(v["outcome"], "ignored", "{v}");
    assert_eq!(r.n("SELECT count(*) FROM turns"), 0);
}

#[test]
fn a_hook_found_in_two_agents_is_unauthorized_and_reported() {
    let mut r = Rig::new();
    for a in ["mel", "ops"] {
        r.write_jobs(
            a,
            &json!([{"id": "w", "trigger": webhook(), "task": "t", "mac": r.mac, "hook": "hdup"}]),
        );
        r.set_secret(a, "w", &k('a'));
    }
    let v = r.fire("hdup", &k('a'), "{}");
    assert_eq!(
        (v["outcome"].as_str(), v["code"].as_str()),
        (Some("refused"), Some("unauthorized")),
        "{v}"
    );
    assert_eq!(r.n("SELECT count(*) FROM turns"), 0);
    let out = r.hooks(None).unwrap();
    assert_eq!(out["hooks"], json!([]));
    assert!(
        out["problems"].to_string().contains("more than one agent"),
        "{out}"
    );
    // The daemon reads the master key for a delivery only when a record could answer it.
    assert!(!hook_keys::fire_key_exists(&r.core, &json!({"hook": "hdup"})).unwrap());
}

#[test]
fn the_daemon_resolves_the_hook_before_asking_whether_a_key_exists() {
    let r = Rig::new();
    r.imported("mel", "r1", &[webhook()]);
    let params = json!({"hook": "r1", "headers": {}, "body": "", "caller": "cloud"});
    assert!(
        !hook_keys::fire_key_exists(&r.core, &params).unwrap(),
        "no record yet"
    );
    r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap();
    assert!(hook_keys::fire_key_exists(&r.core, &params).unwrap());
    assert!(!hook_keys::fire_key_exists(&r.core, &json!({"hook": "hnone"})).unwrap());
    // By job, as before.
    assert!(hook_keys::fire_key_exists(&r.core, &json!({"agent": "mel", "id": "r1-1"})).unwrap());
}

#[test]
fn a_paused_first_job_does_not_stop_the_hook_and_all_paused_says_paused() {
    let mut r = Rig::new();
    r.imported("mel", "r1", &[webhook(), webhook()]);
    let key = r.key(&json!({"agent": "mel", "id": "r1-1"})).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    r.call(
        "schedule.setPaused",
        &json!({"agent": "mel", "id": "r1-1", "paused": true}),
    )
    .unwrap();
    let v = r.fire("r1", &key, "{}");
    assert_eq!(v["outcome"], "fired", "{v}");
    assert_eq!(
        r.n("SELECT count(*) FROM sched_fires WHERE job = 'r1-2' AND outcome = 'fired'"),
        1
    );
    r.call(
        "schedule.setPaused",
        &json!({"agent": "mel", "id": "r1-2", "paused": true}),
    )
    .unwrap();
    let v = r.fire("r1", &key, "{}");
    assert_eq!(
        (v["outcome"].as_str(), v["code"].as_str()),
        (Some("refused"), Some("paused")),
        "{v}"
    );
}

#[test]
fn another_macs_job_of_the_hook_is_not_the_fires_to_try_or_count() {
    let mut r = Rig::new();
    r.write_jobs(
        "mel",
        &json!([
            {"id": "theirs", "trigger": webhook(), "task": "t", "mac": OTHER_MAC, "hook": "hshared"},
            {"id": "mine", "trigger": webhook(), "task": "t", "mac": r.mac, "hook": "hshared"},
        ]),
    );
    r.write_jobs(
        "ops",
        &json!([{"id": "x", "trigger": webhook(), "task": "t", "mac": OTHER_MAC, "hook": "hshared"}]),
    );
    r.set_secret("mel", "mine", &k('a'));
    let v = r.fire("hshared", &k('a'), "{}");
    assert_eq!(v["outcome"], "fired", "{v}");
}
