#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use serde_json::{Value, json};

use super::kit::{Home, tables};
use super::service_env::{MARK, apply, scrub, service_env};
use super::session::Env;

/// A home with `echo` needing `jev`, opting into `env_from`, and the service spec.
fn home(name: &str, env_from: &str, spec: &Value, tbl: &Value) -> Home {
    let h = Home::new(name);
    h.agent("echo", &["jev"]);
    h.write(
        "kith/agents/echo/role/capabilities.yaml",
        &format!("needs: [jev]\nenv_from: [{env_from}]\n"),
    );
    h.service("jev", spec);
    h.tables(tbl);
    h
}

fn spec() -> Value {
    json!({
        "kind": "mcp",
        "browsers": ["chrome"],
        "secrets": ["API_KEY"],
        "mcp": {"command": "x", "env": {
            "JEV_BROWSER": "$KITH_BROWSER",
            "JEV_BROWSER_PROFILE": "$KITH_BROWSER_PROFILE",
            "WHO": "agent-$KITH_AGENT",
            "API_KEY": "plain-but-secret",
            "LEAK": "$SECRET_X"
        }}
    })
}

fn tbl() -> Value {
    let mut t = tables();
    t["grants"] = json!({"echo": {"jev": "p1"}});
    t["profiles"] = json!({"p1": {"API_KEY": "env:API_KEY"}});
    t
}

fn run(h: &Home, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env = h.env();
    env.extend(
        extra
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    service_env(&h.ctx(), &env, "echo").vars
}

fn val<'a>(vars: &'a [(String, String)], k: &str) -> Option<&'a str> {
    vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

#[test]
fn an_opted_in_granted_service_exports_its_browser_and_settings() {
    let h = home("ok", "jev", &spec(), &tbl());
    let vars = run(&h, &[]);
    assert!(
        val(&vars, "JEV_BROWSER_PROFILE")
            .unwrap()
            .ends_with("/browsers/echo")
    );
    assert_eq!(val(&vars, "JEV_BROWSER"), Some("chrome"));
    assert_eq!(val(&vars, "WHO"), Some("agent-echo"));
    // nothing was created on disk
    assert!(!h.0.join("home/.kith/browsers").exists());
}

#[test]
fn a_secret_var_is_never_exported_even_when_an_override_names_it() {
    let mut t = tbl();
    t["env"] = json!({"echo": {"jev": {"API_KEY": "override", "OTHER": "ok"}}});
    let h = home("secret", "jev", &spec(), &t);
    let vars = run(&h, &[("API_KEY", "launcher-secret")]);
    assert_eq!(val(&vars, "API_KEY"), None);
    assert!(!format!("{vars:?}").contains("launcher-secret"));
}

#[test]
fn an_override_exports_only_a_name_the_spec_lists() {
    let mut t = tbl();
    t["env"] = json!({"echo": {"jev": {
        "WHO": "kept-override",
        "OPENAI_API_KEY": "sk-literal-pasted",
        "OTHER": "plain"}}});
    let h = home("speconly", "jev", &spec(), &t);
    let vars = run(&h, &[]);
    assert_eq!(val(&vars, "WHO"), Some("kept-override"));
    assert_eq!(val(&vars, "OPENAI_API_KEY"), None);
    assert_eq!(val(&vars, "OTHER"), None);
    assert!(!format!("{vars:?}").contains("sk-literal-pasted"));
}

#[test]
fn a_nested_launch_does_not_keep_the_enclosing_agents_values() {
    // A's launch: its exports land and are recorded.
    let h = home("nest", "jev", &spec(), &tbl());
    let mut a_env = h.env();
    apply(&mut a_env, run(&h, &[]));
    let a_profile = a_env["JEV_BROWSER_PROFILE"].clone();
    assert!(a_profile.ends_with("/browsers/echo"));
    assert!(a_env[MARK].split(',').any(|n| n == "JEV_BROWSER_PROFILE"));

    // B, launched from inside A's run, exports nothing (a guest, or no env_from): none of A's values stay.
    let mut b_env = a_env.clone();
    scrub(&mut b_env);
    apply(&mut b_env, Vec::new());
    for k in [
        "JEV_BROWSER",
        "JEV_BROWSER_PROFILE",
        "WHO",
        MARK,
        "HQ_SERVICE_ENV",
    ] {
        assert!(!b_env.contains_key(k), "{k}");
    }
    assert!(!format!("{b_env:?}").contains(&a_profile));

    // B exports its own: they replace A's instead of being skipped as "already set".
    let mut b_env = a_env.clone();
    crate::launch::assemble::sync_env(&mut b_env); // a nested launch sees KITH_* mirrored as HQ_*
    scrub(&mut b_env);
    apply(
        &mut b_env,
        vec![("JEV_BROWSER_PROFILE".to_owned(), "/b/profile".to_owned())],
    );
    assert_eq!(b_env["JEV_BROWSER_PROFILE"], "/b/profile");
    assert!(!b_env.contains_key("WHO"));
    assert_eq!(b_env[MARK], "JEV_BROWSER_PROFILE");
    assert!(!b_env.contains_key("HQ_SERVICE_ENV"));
}

#[test]
fn a_mark_from_the_caller_never_takes_out_what_the_launch_sets() {
    // The caller sets the mark itself, naming what the launch protects with: plan.rs scrubs the inherited env first, then
    // sets the box and owner, then applies its exports. Nothing the launch set is gone, and HOME stays.
    let mut env = Env::from([
        (
            MARK.to_owned(),
            "KITH_RUN_BOX,KITH_OWNER,HOME,PATH,HQ_OWNER,LEFTOVER".to_owned(),
        ),
        ("HOME".to_owned(), "/home/k".to_owned()),
        ("PATH".to_owned(), "/usr/bin".to_owned()),
        ("LEFTOVER".to_owned(), "from A".to_owned()),
    ]);
    crate::launch::assemble::sync_env(&mut env);
    scrub(&mut env);
    env.insert("KITH_RUN_BOX".to_owned(), "reader".to_owned());
    env.insert("KITH_OWNER".to_owned(), "1".to_owned());
    apply(
        &mut env,
        vec![("JEV_BROWSER".to_owned(), "chrome".to_owned())],
    );
    assert_eq!(env["KITH_RUN_BOX"], "reader");
    assert_eq!(env["KITH_OWNER"], "1");
    assert_eq!(env["HOME"], "/home/k");
    assert_eq!(env["PATH"], "/usr/bin");
    assert!(!env.contains_key("LEFTOVER"));
    assert_eq!(env[MARK], "JEV_BROWSER");
}

#[test]
fn a_reference_value_is_never_exported_or_resolved() {
    let mut t = tbl();
    t["env"] = json!({"echo": {"jev": {
        "R1": "keychain:kith/p1#X", "R2": "op://v/i/f", "R3": "env-file:/f#X", "R4": "env:SECRET_X"}}});
    let h = home("refs", "jev", &spec(), &t);
    let vars = run(&h, &[("SECRET_X", "s3cret")]);
    for k in ["R1", "R2", "R3", "R4"] {
        assert_eq!(val(&vars, k), None, "{k}");
    }
    assert!(!format!("{vars:?}").contains("s3cret"));
}

#[test]
fn dollar_vars_expand_only_from_the_fixed_set() {
    let h = home("expand", "jev", &spec(), &tbl());
    let vars = run(&h, &[("SECRET_X", "s3cret")]);
    assert_eq!(val(&vars, "LEAK"), None);
    assert!(!format!("{vars:?}").contains("s3cret"));
}

#[test]
fn needs_without_env_from_exports_nothing() {
    let h = home("noopt", "", &spec(), &tbl());
    assert!(run(&h, &[]).is_empty());
}

#[test]
fn a_service_not_in_needs_or_not_granted_exports_nothing() {
    let h = home("notneeded", "jev", &spec(), &tbl());
    h.write(
        "kith/agents/echo/role/capabilities.yaml",
        "needs: []\nenv_from: [jev]\n",
    );
    assert!(run(&h, &[]).is_empty());
    let mut t = tbl();
    t["grants"] = json!({});
    let h = home("ungranted", "jev", &spec(), &t);
    let made = service_env(&h.ctx(), &h.env(), "echo");
    assert!(made.vars.is_empty());
    assert_eq!(made.notes.len(), 1);
}

#[test]
fn a_guest_launch_exports_nothing() {
    let h = home("guest", "jev", &spec(), &tbl());
    let mut env = h.env();
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    assert!(service_env(&h.ctx(), &env, "echo").vars.is_empty());
}

#[test]
fn a_name_already_set_is_not_overwritten() {
    let mut env = Env::from([
        ("A".to_owned(), "mine".to_owned()),
        ("E".to_owned(), String::new()),
    ]);
    let vars = vec![
        ("A".to_owned(), "theirs".to_owned()),
        ("B".to_owned(), "new".to_owned()),
        ("E".to_owned(), "filled".to_owned()),
    ];
    apply(&mut env, vars);
    assert_eq!(env["A"], "mine");
    assert_eq!(env["B"], "new");
    assert_eq!(env["E"], "filled");
    // only what this launch set is recorded: the launcher's own A is not ours to take out later
    assert_eq!(env[MARK], "B,E");
}
