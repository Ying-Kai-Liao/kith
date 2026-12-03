#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The page rows on a real core.db and a real kernel folder: A2 (data shows only under the schema it was filled under),
//! who fills, the two-phase race, the cap before the parse, and what a bind checks.

use std::cell::RefCell;
use std::path::Path;

use kith_api::Principal;
use serde_json::{Value, json};

use super::{Where, call, fill};
use crate::db::{Core, MIGRATIONS};
use crate::error::{Error, Result};
use crate::layout::Layout;
use crate::start_with;
use crate::tests::machine;
use crate::wake::CoreLock;

struct Lock(RefCell<Core>);

impl CoreLock for Lock {
    fn with_core<R>(&self, f: impl FnOnce(&mut Core) -> Result<R>) -> Result<R> {
        f(&mut self.0.borrow_mut())
    }
}

struct Rig {
    t: tempfile::TempDir,
    lock: Lock,
    at: Where,
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The kind `demo`: a glance, a page list, a page section for pictures.
fn demo(types_of_a: &Value) -> String {
    json!({
        "format": 1, "name": "demo", "title": "Demo", "when": "now",
        "inputs": [
            {"id": "repo", "label": "Repo", "kind": "text", "required": true, "pattern": "repo", "maxChars": 20},
            {"id": "label", "label": "Label", "kind": "text", "required": false, "maxChars": 5, "default": "bug"},
        ],
        "sections": [
            {"id": "glance", "title": "Glance", "place": "glance", "blocks": {"types": ["progress"], "max": 1},
             "fill": {"agent": "@owner"}},
            {"id": "a", "title": "A", "place": "page", "blocks": {"types": types_of_a, "max": 2},
             "fill": {"agent": "@owner"}},
            {"id": "b", "title": "B", "place": "page", "blocks": {"types": ["text"], "max": 1},
             "fill": {"agent": "@owner"}},
            {"id": "pic", "title": "Pictures", "place": "page", "blocks": {"types": ["image"], "max": 1},
             "fill": {"agent": "@owner"}},
        ],
    })
    .to_string()
}

fn rig() -> Rig {
    let (t, m) = machine();
    let core = start_with(&Layout::new(&m), MIGRATIONS).expect("start");
    let root = t.path();
    put(
        &root.join("kernel/kinds/topics/kind.json"),
        &json!({"format": 1, "name": "topics", "title": "Topics", "sections": []}).to_string(),
    );
    put(
        &root.join("kernel/kinds/demo/kind.json"),
        &demo(&json!(["text", "rows"])),
    );
    for agent in ["coder", "other"] {
        put(
            &root.join("agents").join(agent).join("role/agent.md"),
            "---\nname: x\n---\n",
        );
    }
    put(
        &root.join("state/projects.json"),
        &json!({"projects": {"kith": {"remotes": ["github.com/me/kith"], "paths": ["/work/kith"]}, "other": {}}}).to_string(),
    );
    let at = Where {
        kernel: root.join("kernel"),
        agents: root.join("agents"),
        state: root.join("state"),
    };
    Rig {
        t,
        lock: Lock(RefCell::new(core)),
        at,
    }
}

impl Rig {
    fn row(&self, who: Principal, method: &str, p: &Value) -> Result<Value> {
        call(&self.lock, who, method, p, &self.at)
    }

    fn owner(&self, method: &str, p: &Value) -> Value {
        self.row(Principal::Owner, method, p)
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    fn bind(&self, agent: &str) -> Value {
        self.owner("page.bind", &json!({"project": "kith", "kind": "kith/demo", "agent": agent, "inputs": {"repo": "me/kith"}}))
    }

    fn get(&self) -> Value {
        self.owner("page.get", &json!({"project": "kith"}))
    }

    fn schema(&self, section: &str) -> String {
        let page = self.get();
        let s = page["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == section)
            .unwrap();
        s["schema"].as_str().unwrap().to_owned()
    }

    fn data(&self, section: &str) -> Option<Value> {
        let page = self.get();
        let s = page["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == section)?;
        s.get("data").cloned()
    }

    fn fill_as(
        &self,
        who: Principal,
        extra: &Value,
        section: &str,
        schema: &str,
        blocks: &str,
    ) -> Result<Value> {
        let mut p =
            json!({"project": "kith", "section": section, "schema": schema, "blocksJson": blocks});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        self.row(who, "page.fill", &p)
    }

    fn fill(&self, section: &str, blocks: &str) -> Value {
        self.fill_as(
            Principal::Owner,
            &json!({}),
            section,
            &self.schema(section),
            blocks,
        )
        .unwrap()
    }

    fn count(&self, sql: &str) -> i64 {
        self.lock
            .with_core(|c| Ok(c.conn().query_row(sql, [], |r| r.get(0)).unwrap()))
            .unwrap()
    }

    fn exec(&self, sql: &str) {
        self.lock
            .with_core(|c| {
                c.conn().execute_batch(sql).unwrap();
                Ok(())
            })
            .unwrap();
    }

    fn kind_json(&self, text: &str) {
        put(&self.t.path().join("kernel/kinds/demo/kind.json"), text);
    }
}

const HELLO: &str = r#"[{"type":"text","md":"hello"}]"#;

#[test]
fn an_unbound_project_is_the_default_kind() {
    let r = rig();
    let page = r.get();
    assert_eq!(page["bound"], false);
    assert_eq!(
        (page["kind"].as_str(), page["rev"].as_i64()),
        (Some("kith/topics"), Some(0))
    );
    assert_eq!(page["sections"], json!([]));
    assert!(
        page["from"].as_str().unwrap().ends_with("kernel/kinds"),
        "{page}"
    );
}

#[test]
fn a_fill_shows_under_its_schema_and_each_fill_bumps_the_section_rev() {
    let r = rig();
    r.bind("coder");
    assert!(r.data("a").is_none());
    let first = r.fill("a", HELLO);
    assert_eq!(
        (first["ok"].as_bool(), first["code"].as_str()),
        (Some(true), Some("filled")),
        "{first}"
    );
    assert_eq!(first["rev"], 1);
    let data = r.data("a").unwrap();
    assert_eq!(data["filledBy"], "owner");
    assert_eq!(
        data["blocks"][0]["fallback"], "hello",
        "the core wrote the twin"
    );
    let second = r.fill("a", r#"[{"type":"text","md":"again"}]"#);
    assert_eq!(second["rev"], 2);
    assert_eq!(r.data("a").unwrap()["rev"], 2);
}

#[test]
fn a_fill_with_a_stale_schema_is_stale_and_says_the_current_one() {
    let r = rig();
    r.bind("coder");
    let said = r
        .fill_as(Principal::Owner, &json!({}), "a", "0000000000000000", HELLO)
        .unwrap();
    assert_eq!(said["code"], "stale");
    assert_eq!(said["schema"], r.schema("a"));
    assert_eq!(r.count("SELECT COUNT(*) FROM section_data"), 0);
}

#[test]
fn a_fill_into_a_removed_section_is_stale() {
    let r = rig();
    r.bind("coder");
    let schema = r.schema("b");
    r.kind_json(&json!({"format": 1, "name": "demo", "title": "Demo", "sections": []}).to_string());
    let said = r
        .fill_as(Principal::Owner, &json!({}), "b", &schema, HELLO)
        .unwrap();
    assert_eq!(said["code"], "stale", "{said}");
}

#[test]
fn a_fill_with_nothing_bound_says_so() {
    let r = rig();
    let said = r
        .fill_as(Principal::Owner, &json!({}), "a", "0000000000000000", HELLO)
        .unwrap();
    assert_eq!(said["code"], "notBound");
}

#[test]
fn the_host_fills_only_as_the_bindings_agent_and_the_owner_carries_no_agent() {
    let r = rig();
    r.bind("coder");
    let schema = r.schema("a");
    let other = r
        .fill_as(
            Principal::Host,
            &json!({"agent": "other", "run": "r1"}),
            "a",
            &schema,
            HELLO,
        )
        .unwrap();
    assert_eq!(other["code"], "notFiller");
    assert!(r.data("a").is_none());
    let right = r
        .fill_as(
            Principal::Host,
            &json!({"agent": "coder", "run": "r2"}),
            "a",
            &schema,
            HELLO,
        )
        .unwrap();
    assert_eq!(right["code"], "filled", "{right}");
    let data = r.data("a").unwrap();
    assert_eq!(
        (data["filledBy"].as_str(), data["run"].as_str()),
        (Some("coder"), Some("r2"))
    );
    // The Host must say who, and the Owner must not.
    assert!(matches!(
        r.fill_as(Principal::Host, &json!({}), "a", &schema, HELLO),
        Err(Error::BadParams(_))
    ));
    assert!(matches!(
        r.fill_as(
            Principal::Host,
            &json!({"agent": "coder"}),
            "a",
            &schema,
            HELLO
        ),
        Err(Error::BadParams(_))
    ));
    assert!(matches!(
        r.fill_as(
            Principal::Owner,
            &json!({"agent": "coder"}),
            "a",
            &schema,
            HELLO
        ),
        Err(Error::BadParams(_))
    ));
    assert!(matches!(
        r.fill_as(Principal::Owner, &json!({"run": "r"}), "a", &schema, HELLO),
        Err(Error::BadParams(_))
    ));
}

#[test]
fn editing_the_kind_hides_the_data_and_putting_it_back_shows_it_again() {
    let r = rig();
    r.bind("coder");
    r.fill("a", HELLO);
    assert!(r.data("a").is_some());
    let before = demo(&json!(["text", "rows"]));
    r.kind_json(&demo(&json!(["text"])));
    assert!(
        r.data("a").is_none(),
        "the rules changed: the data is hidden"
    );
    r.kind_json(&before);
    assert!(
        r.data("a").is_some(),
        "back under the same rules: shown again"
    );
}

#[test]
fn a_rebind_to_another_agent_hides_the_data() {
    let r = rig();
    r.bind("coder");
    r.fill("a", HELLO);
    let again = r.bind("other");
    assert_eq!(again["rev"], 2);
    assert!(r.data("a").is_none());
    assert_eq!(r.get()["agent"], "other");
}

#[test]
fn a_rename_hides_the_data_until_the_new_name_fills() {
    let r = rig();
    r.bind("coder");
    r.fill("a", HELLO);
    // What `agents.rename` does to these two columns (see authority/agents.rs).
    r.exec("UPDATE project_pages SET agent = 'builder'; UPDATE section_data SET filled_by = 'builder' WHERE filled_by = 'coder'");
    assert!(r.data("a").is_none());
    let filled = r
        .fill_as(
            Principal::Host,
            &json!({"agent": "builder", "run": "r"}),
            "a",
            &r.schema("a"),
            HELLO,
        )
        .unwrap();
    assert_eq!(filled["code"], "filled");
    assert_eq!(r.data("a").unwrap()["filledBy"], "builder");
}

#[test]
fn a_bind_between_the_two_locks_makes_the_fill_stale_and_writes_nothing() {
    let r = rig();
    r.bind("coder");
    let schema = r.schema("a");
    let p = json!({"project": "kith", "section": "a", "schema": schema, "blocksJson": HELLO});
    let said = fill::fill(&r.lock, Principal::Owner, &p, &r.at, &|| {
        r.bind("coder");
    })
    .unwrap();
    assert_eq!(said["code"], "stale", "{said}");
    assert_eq!(r.count("SELECT COUNT(*) FROM section_data"), 0);
}

#[test]
fn too_many_bytes_are_refused_before_they_are_parsed() {
    let r = rig();
    r.bind("coder");
    // Not JSON at all: were it parsed first, this would be `refused`.
    let big = "x".repeat(kith_kernel::kinds::FILL_MAX_BYTES + 1);
    let said = r
        .fill_as(Principal::Owner, &json!({}), "a", &r.schema("a"), &big)
        .unwrap();
    assert_eq!(said["code"], "tooLarge");
    let broken = r
        .fill_as(Principal::Owner, &json!({}), "a", &r.schema("a"), "[")
        .unwrap();
    assert_eq!(
        (
            broken["code"].as_str(),
            broken["refusals"][0]["code"].as_str()
        ),
        (Some("refused"), Some("BadJson"))
    );
}

#[test]
fn the_validators_lines_come_back_and_nothing_is_written() {
    let r = rig();
    r.bind("coder");
    let said = r
        .fill_as(
            Principal::Owner,
            &json!({}),
            "a",
            &r.schema("a"),
            r#"[{"type":"progress","label":"x","done":1,"total":2}]"#,
        )
        .unwrap();
    assert_eq!(said["code"], "refused");
    assert_eq!(said["refusals"][0]["code"], "TypeNotHere");
    assert_eq!(said["refusals"][0]["index"], 0);
    // The section's own max, after the validator's.
    let three = r#"[{"type":"text","md":"1"},{"type":"text","md":"2"},{"type":"text","md":"3"}]"#;
    assert_eq!(r.fill("a", three)["code"], "refused");
    assert_eq!(r.count("SELECT COUNT(*) FROM section_data"), 0);
}

#[test]
fn a_fill_that_names_a_file_is_refused_by_the_core() {
    let r = rig();
    r.bind("coder");
    let said = r.fill(
        "pic",
        r#"[{"type":"image","file":"abc12345","alt":"a picture"}]"#,
    );
    assert_eq!(said["code"], "files", "{said}");
    assert_eq!(said["files"], json!(["abc12345"]));
    assert_eq!(r.count("SELECT COUNT(*) FROM section_data"), 0);
}

#[test]
fn a_dry_run_checks_and_writes_nothing() {
    let r = rig();
    r.bind("coder");
    let said = r
        .fill_as(
            Principal::Owner,
            &json!({"dryRun": true}),
            "a",
            &r.schema("a"),
            HELLO,
        )
        .unwrap();
    assert_eq!(said["code"], "checked");
    assert_eq!(said["twin"], "hello");
    assert_eq!(r.count("SELECT COUNT(*) FROM section_data"), 0);
    let bad = r
        .fill_as(
            Principal::Owner,
            &json!({"dryRun": true}),
            "a",
            &r.schema("a"),
            "{}",
        )
        .unwrap();
    assert_eq!(bad["code"], "refused");
}

#[test]
fn the_sweep_drops_old_rows_no_page_shows_and_keeps_the_ones_it_does() {
    let r = rig();
    r.bind("coder");
    let (shown, old) = (r.schema("b"), 1_i64);
    r.exec(&format!(
        "INSERT INTO section_data (project, section, schema, blocks, filled_by, rev, at) VALUES
            ('kith', 'b', '{shown}', '[]', 'owner', 1, {old}),
            ('kith', 'pic', 'old-schema', '[]', 'owner', 1, {old}),
            ('kith', 'gone', '{shown}', '[]', 'owner', 1, {old}),
            ('elsewhere', 'gone', 'x', '[]', 'owner', 1, {old})"
    ));
    assert_eq!(r.fill("a", HELLO)["code"], "filled");
    let left: Vec<String> = r
        .lock
        .with_core(|c| {
            let mut st = c
                .conn()
                .prepare("SELECT project || '/' || section FROM section_data ORDER BY 1")
                .unwrap();
            Ok(st
                .query_map([], |x| x.get::<_, String>(0))
                .unwrap()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap())
        })
        .unwrap();
    assert_eq!(
        left,
        ["elsewhere/gone", "kith/a", "kith/b"],
        "another project's rows are not this fill's to sweep"
    );
}

#[test]
fn a_bound_kind_that_will_not_load_says_why_and_shows_no_sections() {
    let r = rig();
    r.bind("coder");
    r.fill("a", HELLO);
    r.kind_json(&json!({"format": 9, "name": "demo", "title": "Demo", "sections": []}).to_string());
    let page = r.get();
    assert_eq!(page["bound"], true);
    assert_eq!(page["sections"], json!([]));
    assert!(
        page["error"].as_str().unwrap().contains("newer kith"),
        "{page}"
    );
    let said = r
        .fill_as(Principal::Owner, &json!({}), "a", "0000000000000000", HELLO)
        .unwrap();
    assert_eq!(said["code"], "stale");
}

#[test]
fn glances_list_every_binding_with_its_glance_only_on_schema_equality() {
    let r = rig();
    r.bind("coder");
    r.owner("page.bind", &json!({"project": "other", "kind": "kith/demo", "agent": "coder", "inputs": {"repo": "me/other"}}));
    let sec = "glance";
    assert_eq!(
        r.fill(
            sec,
            r#"[{"type":"progress","label":"Since v1","done":2,"total":5,"unit":"PRs"}]"#
        )["code"],
        "filled"
    );
    let all = r.owner("page.glances", &json!({}));
    let pages = all["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2);
    let of = |p: &str| pages.iter().find(|x| x["project"] == p).unwrap();
    assert_eq!(of("kith")["title"], "Demo");
    assert_eq!(of("kith")["glance"][0]["type"], "progress");
    assert!(of("other")["glance"].is_null());
    r.exec("UPDATE section_data SET schema = 'moved on'");
    assert!(r.owner("page.glances", &json!({}))["pages"][0]["glance"].is_null());
}

#[test]
fn bind_resolves_aliases_checks_agent_and_inputs_and_keeps_the_previous_row() {
    let r = rig();
    let by_remote = r.owner("page.bind", &json!({"project": "github.com/me/kith", "kind": "kith/demo", "agent": "coder", "inputs": {"repo": "me/kith"}}));
    assert_eq!(
        (by_remote["project"].as_str(), by_remote["rev"].as_i64()),
        (Some("kith"), Some(1))
    );
    assert_eq!(by_remote["jobs"], json!([]));
    assert_eq!(by_remote["sections"], json!(["glance", "a", "b", "pic"]));
    let refused = |p: Value| {
        r.row(Principal::Owner, "page.bind", &p)
            .unwrap_err()
            .to_string()
    };
    let base = |extra: Value| {
        let mut p = json!({"project": "kith", "kind": "kith/demo", "agent": "coder", "inputs": {"repo": "me/kith"}});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    assert!(refused(base(json!({"project": "nobody"}))).contains("no project"));
    assert!(refused(base(json!({"kind": "kith/nothing"}))).contains("kith/nothing"));
    assert!(refused(base(json!({"agent": null}))).contains("--agent"));
    assert!(refused(base(json!({"agent": "ghost"}))).contains("not an agent"));
    assert!(refused(base(json!({"agent": "../coder"}))).contains("not an agent"));
    assert!(refused(base(json!({"inputs": {}}))).contains("needs repo"));
    assert!(refused(base(json!({"inputs": {"repo": "not-a-repo"}}))).contains("not a repo"));
    assert!(
        refused(base(json!({"inputs": {"repo": "me/kith", "extra": "x"}})))
            .contains("no input extra")
    );
    assert!(
        refused(base(
            json!({"inputs": {"repo": "me/kith", "label": "toolong"}})
        ))
        .contains("over 5 characters")
    );
    assert!(
        refused(base(
            json!({"inputs": {"repo": "me/kith", "label": "x".repeat(5000)}})
        ))
        .contains("4096")
    );
    assert!(refused(base(json!({"kind": "kith/topics"}))).contains("no sections an agent fills"));
    // The default shows up in the stored inputs; a second bind keeps the first as `prev`.
    let again = r.bind("other");
    assert_eq!(again["rev"], 2);
    assert_eq!(
        r.get()["inputs"],
        json!({"label": "bug", "repo": "me/kith"})
    );
    let prev: String = r
        .lock
        .with_core(|c| {
            Ok(c.conn()
                .query_row("SELECT prev FROM project_pages", [], |x| x.get(0))
                .unwrap())
        })
        .unwrap();
    let prev: Value = serde_json::from_str(&prev).unwrap();
    assert_eq!(
        (prev["agent"].as_str(), prev["rev"].as_i64()),
        (Some("coder"), Some(1))
    );
}

#[test]
fn a_dry_bind_writes_nothing_and_binding_topics_removes_the_row() {
    let r = rig();
    let said = r.owner("page.bind", &json!({"project": "kith", "kind": "kith/demo", "agent": "coder", "inputs": {"repo": "me/kith"}, "dryRun": true}));
    assert_eq!(
        (said["ok"].as_bool(), said["rev"].as_i64()),
        (Some(true), Some(1))
    );
    assert_eq!(r.count("SELECT COUNT(*) FROM project_pages"), 0);
    r.bind("coder");
    assert_eq!(r.count("SELECT COUNT(*) FROM project_pages"), 1);
    let off = r.owner(
        "page.bind",
        &json!({"project": "kith", "kind": "kith/topics"}),
    );
    assert_eq!(
        (off["rev"].as_i64(), off["kind"].as_str()),
        (Some(0), Some("kith/topics"))
    );
    assert_eq!(r.count("SELECT COUNT(*) FROM project_pages"), 0);
    assert_eq!(r.get()["bound"], false);
}

#[test]
fn the_rows_are_open_to_the_right_connections_and_no_run_socket_row_reaches_them() {
    use kith_api::{METHODS, method};
    for name in ["page.get", "page.glances", "page.fill"] {
        assert_eq!(
            method(name).unwrap().principals,
            [Principal::Owner, Principal::Host],
            "{name}"
        );
    }
    assert_eq!(method("page.bind").unwrap().principals, [Principal::Owner]);
    // A run's token reaches the `run.*` rows only, and none of them is a page row.
    assert!(!METHODS.iter().any(|m| m.name.starts_with("run.page")));
    for m in METHODS.iter().filter(|m| m.name.starts_with("page.")) {
        assert!(!m.principals.contains(&Principal::RunToken), "{}", m.name);
        assert!(
            !m.principals.contains(&Principal::Member) && !m.principals.contains(&Principal::Bot),
            "{}",
            m.name
        );
    }
    // The connection's principal decides at the door: the host may not bind.
    let p = json!({"project": "kith", "kind": "kith/topics"});
    assert!(matches!(
        crate::call::check(Principal::Host, "page.bind", &p),
        Err(Error::NotAllowed(_))
    ));
    assert!(matches!(
        crate::call::check(Principal::RunToken, "page.get", &json!({"project": "kith"})),
        Err(Error::NotAllowed(_))
    ));
    // Strict params: what a row does not declare is refused, what the host's owner client adds is taken.
    let get = json!({"project": "kith", "kernel": "/k", "home": "/h", "env": {"KITH_HOME": "/h"}});
    assert!(crate::call::check(Principal::Owner, "page.get", &get).is_ok());
    assert!(
        crate::call::check(
            Principal::Owner,
            "page.get",
            &json!({"project": "kith", "stray": 1})
        )
        .is_err()
    );
}

#[test]
fn a_call_s_kernel_param_is_ignored_the_core_reads_its_own_kinds() {
    let r = rig();
    let page = r.owner(
        "page.get",
        &json!({"project": "kith", "kernel": "/no/such/kernel"}),
    );
    assert!(
        page["from"]
            .as_str()
            .unwrap()
            .starts_with(r.t.path().to_str().unwrap()),
        "{page}"
    );
}

#[test]
fn the_kernel_is_the_installed_clis_and_only_then_the_homes() {
    let t = tempfile::tempdir().unwrap();
    let (machine, home) = (t.path().join("machine"), t.path().join("home/kernel"));
    std::fs::create_dir_all(home.join("kinds")).unwrap();
    // Nothing installed: the home's kernel.
    assert_eq!(super::kernel_of(None, &machine, &home), home);
    let flat = machine.join("share/kith/kernel");
    std::fs::create_dir_all(flat.join("kinds")).unwrap();
    assert_eq!(super::kernel_of(None, &machine, &home), flat);
    let cli = machine.join("cli/current/share/kith/kernel");
    std::fs::create_dir_all(cli.join("kinds")).unwrap();
    assert_eq!(
        super::kernel_of(None, &machine, &home),
        cli,
        "the CLI beats the flat install and the home"
    );
    let dev = std::ffi::OsString::from("/dev/kernel");
    assert_eq!(
        super::kernel_of(Some(dev), &machine, &home),
        Path::new("/dev/kernel")
    );
    assert_eq!(
        super::kernel_of(Some("".into()), &machine, &home),
        cli,
        "empty is unset"
    );
}

#[test]
fn a_bind_sweeps_old_rows_the_new_kind_does_not_show() {
    let r = rig();
    r.bind("coder");
    r.exec("INSERT INTO section_data (project, section, schema, blocks, filled_by, rev, at) VALUES ('kith', 'gone', 'x', '[]', 'owner', 1, 1), ('other', 'gone', 'x', '[]', 'owner', 1, 1)");
    r.bind("coder");
    assert_eq!(
        r.count("SELECT COUNT(*) FROM section_data WHERE project = 'kith'"),
        0
    );
    assert_eq!(
        r.count("SELECT COUNT(*) FROM section_data WHERE project = 'other'"),
        1
    );
    r.exec("INSERT INTO section_data (project, section, schema, blocks, filled_by, rev, at) VALUES ('kith', 'gone', 'x', '[]', 'owner', 1, 1)");
    r.owner(
        "page.bind",
        &json!({"project": "kith", "kind": "kith/topics"}),
    );
    assert_eq!(
        r.count("SELECT COUNT(*) FROM section_data WHERE project = 'kith'"),
        0
    );
}
