#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};

use super::authority::test_client;
use super::kit::{Fake, Home, NOTE, path_str, svca, tables};
use super::mcp::{Starter, exec_program, mcp_config};
use super::pyjson;

/// A home with `echo` needing `svca`, the profile granted and its token in the environment of the run.
fn home(name: &str) -> (Home, super::session::Env) {
    let h = Home::new(name);
    h.agent("echo", &["svca"]);
    h.service("svca", &svca());
    h.tables(&tables());
    let mut env = h.env();
    env.insert("SVC_TOKEN".to_owned(), "tok".to_owned());
    (h, env)
}

/// What the host's mirror writes for a connector: the server is the host's proxy, which asks the host on every call. A guest's
/// run starts no other kind.
fn proxy_services(h: &Home) {
    let proxy = |kind: &str| {
        json!({
            "kind": "mcp",
            "secrets": ["TOKEN"],
            "connector": {"id": "svca", "kind": kind},
            "mcp": {"command": "kith", "args": ["serve", "mcp", kind, "--connector", "svca"], "env": {"WHO": "agent-$KITH_AGENT"}}
        })
    };
    h.service("svca", &proxy("remote"));
    h.service("svcb", &proxy("local"));
}

fn config(h: &Home, env: &super::session::Env, starter: &Starter) -> (String, Vec<String>) {
    let made = mcp_config(&h.ctx(), env, "echo", starter).unwrap();
    (pyjson::dumps(&made.config), made.notes)
}

#[test]
fn the_script_form_is_what_the_python_printed() {
    let (h, env) = home("script");
    let k = path_str(&h.kernel());
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(notes, Vec::<String>::new());
    assert_eq!(
        text,
        format!(
            "{{\"mcpServers\": {{\"svca\": {{\"command\": \"{k}/bin/kith-auth\", \"args\": [\"exec\", \"--for\", \"echo\", \"svca\", \"--\", \"{k}/bin/kith\", \"svc\", \"echo\", \"{home}/x\"], \"env\": {{\"WHO\": \"agent-echo\"}}}}}}}}",
            home = path_str(&h.0.join("home"))
        )
    );
}

#[test]
fn the_program_form_names_this_program_and_the_verb() {
    let (h, env) = home("program");
    let k = path_str(&h.kernel());
    let (text, _) = config(&h, &env, &Starter::Program("/p/kith".to_owned()));
    let v: Value = serde_json::from_str(&text).unwrap();
    let server = &v["mcpServers"]["svca"];
    assert_eq!(server["command"], "/p/kith");
    let args = server["args"].as_array().unwrap();
    assert_eq!(
        Value::Array(args[..8].to_vec()),
        json!([
            "kernel",
            "secrets",
            "exec",
            "--for",
            "echo",
            "svca",
            "--",
            format!("{k}/bin/kith")
        ])
    );
    assert_eq!(server["env"], json!({"WHO": "agent-echo"}));
}

#[test]
fn only_a_program_that_lists_the_token_starts_the_servers() {
    let lists = |_: &std::path::Path| true;
    let lists_not = |_: &std::path::Path| false;
    assert_eq!(
        exec_program(Some("/p/kith"), None, lists),
        Starter::Program("/p/kith".to_owned())
    );
    assert_eq!(
        exec_program(Some("/p/kith"), None, lists_not),
        Starter::Script
    );
    assert_eq!(
        exec_program(Some("/p/kith"), Some("python"), lists),
        Starter::Script
    );
    assert_eq!(
        exec_program(Some("/p/kith"), Some("rust"), lists),
        Starter::Program("/p/kith".to_owned())
    );
    assert_eq!(exec_program(Some(""), None, lists), Starter::Script);
    assert_eq!(exec_program(None, None, lists), Starter::Script);
}

#[test]
fn a_server_is_left_out_with_a_line_and_the_exit_stays_ok() {
    let (h, mut env) = home("left-out");
    // no grant
    let mut t = tables();
    t["grants"] = json!({});
    h.tables(&t);
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(text, "{\"mcpServers\": {}}");
    assert_eq!(
        notes,
        [
            "kith: echo needs svca but has no grant; running without it (kith-auth grant echo svca <profile>)"
        ]
    );
    // a secret that does not resolve
    h.tables(&tables());
    env.remove("SVC_TOKEN");
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(text, "{\"mcpServers\": {}}");
    assert_eq!(
        notes,
        [
            "kith-auth: p1: TOKEN does not resolve (env:SVC_TOKEN; kith-auth set p1 TOKEN)",
            "kith: echo: svca skipped this run, its secrets don't resolve (kith-auth ls)"
        ]
    );
}

#[test]
fn a_declared_service_with_no_file_is_a_refusal_a_granted_one_is_skipped() {
    let (h, env) = home("no-file");
    std::fs::remove_file(h.kernel().join("services/svca.json")).unwrap();
    let d = mcp_config(&h.ctx(), &env, "echo", &Starter::Script).unwrap_err();
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "no service 'svca' (kernel/services/, or an agent's services/)"
        )
    );
    // not declared (no `needs`), only granted to the agent's own row: skipped with a note
    h.agent("echo", &[]);
    let made = mcp_config(&h.ctx(), &env, "echo", &Starter::Script).unwrap();
    assert_eq!(made.config, json!({"mcpServers": {}}));
    assert_eq!(
        made.notes,
        [
            "kith: echo: svca is granted but its service file is gone; skipped (kith echo connectors)"
        ]
    );
}

#[test]
fn a_granted_but_not_needed_service_reaches_the_owner_only() {
    let (h, env) = home("connected");
    h.agent("echo", &[]);
    let (text, _) = config(&h, &env, &Starter::Script);
    assert!(text.contains("\"svca\""), "{text}");
    // anything that is no mcp server is left out without a word
    h.service("svca", &json!({"kind": "cli", "secrets": []}));
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!((text.as_str(), notes.len()), ("{\"mcpServers\": {}}", 0));
    // a guest's run gets what the package needs, not what the owner connected
    h.service("svca", &svca());
    let mut guest = env.clone();
    guest.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &guest, "echo", &Starter::Script).unwrap();
    assert_eq!(made.config, json!({"mcpServers": {}}));
}

#[test]
fn the_person_is_copied_into_the_server_s_env() {
    let (h, mut env) = home("person");
    h.agent("echo", &["svca"]);
    // sam has their own grant of their own profile
    let mut t = tables();
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    // no folder variable: the entry is the settings and the person alone
    for name in crate::hostlocal::which::HOST_VARS {
        env.remove(name);
    }
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert_eq!(
        made.config["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo", "KITH_PERSON": "sam"})
    );
    // an engine may give the server only its entry: the host's proxy is told the run's folders and host
    env.insert("KITH_HOME".to_owned(), "/other".to_owned());
    env.insert("KITH_SERVE_DIR".to_owned(), "/sandbox".to_owned());
    env.insert("KITH_SERVE_PORT".to_owned(), String::new());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert_eq!(
        made.config["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo", "KITH_PERSON": "sam", "KITH_SERVE_DIR": "/sandbox", "KITH_HOME": "/other", "HQ_HOME": "/other"})
    );
}

#[test]
fn an_attach_service_gets_the_run_s_folders_and_a_guest_s_run_starts_no_other_kind() {
    let spec = |kind: &str, command: &str, attach: Option<bool>| {
        let args = if command == "kith" {
            json!(["serve", "mcp", kind, "--connector", "svca"])
        } else {
            json!(["server.js"])
        };
        let mut s = json!({
            "kind": "mcp",
            "secrets": ["TOKEN"],
            "connector": {"id": "svca", "kind": kind},
            "mcp": {"command": command, "args": args, "env": {"WHO": "agent-$KITH_AGENT"}}
        });
        if let Some(a) = attach {
            s["attach"] = json!(a);
        }
        s
    };
    // the run's folders are another home's; sam (a guest) has a grant of their own profile, the owner has the usual one
    let run = |s: Value, guest: bool| {
        let (h, mut env) = home("attach-vars");
        let mut t = tables();
        t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
        t["grants"]["echo@sam"] = json!({"svca": "p2"});
        h.tables(&t);
        h.service("svca", &s);
        for name in crate::hostlocal::which::HOST_VARS {
            env.remove(name);
        }
        env.insert("KITH_HOME".to_owned(), "/other".to_owned());
        env.insert("KITH_SERVE_DIR".to_owned(), "/sandbox".to_owned());
        env.insert("KITH_SERVE_PORT".to_owned(), String::new());
        let mut c = h.ctx();
        if guest {
            env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
            c.person = Some("sam".to_owned());
        }
        mcp_config(&c, &env, "echo", &Starter::Script)
            .unwrap()
            .config
    };
    // an attach server through the host's proxy gets the folders
    assert_eq!(
        run(spec("remote", "kith", Some(true)), true)["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo", "KITH_PERSON": "sam", "KITH_SERVE_DIR": "/sandbox", "KITH_HOME": "/other", "HQ_HOME": "/other"})
    );
    // a server that is not the host's proxy gets the folders only with `attach: true`
    assert_eq!(
        run(spec("local", "node", Some(true)), false)["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo", "KITH_SERVE_DIR": "/sandbox", "KITH_HOME": "/other", "HQ_HOME": "/other"})
    );
    assert_eq!(
        run(spec("local", "node", None), false)["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo"})
    );
    assert_eq!(
        run(spec("local", "node", Some(false)), false)["mcpServers"]["svca"]["env"],
        json!({"WHO": "agent-echo"})
    );
    // a guest's run starts no attach server that is not the host's proxy, even with the grant
    assert_eq!(
        run(spec("local", "node", Some(true)), true),
        json!({"mcpServers": {}})
    );
}

#[test]
fn someone_else_s_profile_is_left_out_with_why() {
    let (h, mut env) = home("refused");
    let mut t = tables();
    t["profiles"]["p1"]["person"] = json!("kai");
    t["grants"]["echo@sam"] = json!({"svca": "p1"});
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert_eq!(made.config, json!({"mcpServers": {}}));
    assert_eq!(
        made.notes,
        ["kith: echo: svca left out this run: p1 is not sam's own account for svca"]
    );
}

#[test]
fn the_tombstone_gives_the_same_config_from_the_core_s_view() {
    let (h, env) = home("tombstone");
    let (from_file, _) = config(&h, &env, &Starter::Script);
    h.write("home/.kith/secrets/auth.json", NOTE);
    let fake = Fake::answering(json!({"auth": tables()}));
    test_client(fake.clone(), h.auth());
    let (from_core, notes) = config(&h, &env, &Starter::Script);
    assert_eq!((from_core, notes.len()), (from_file, 0));
    assert_eq!(fake.asked()[0].0, "people.secretsView");
    // the core gone: the refusal, no servers and no guess
    test_client(Fake::failing(false, "no core daemon answers"), h.auth());
    let d = mcp_config(&h.ctx(), &env, "echo", &Starter::Script).unwrap_err();
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            3,
            "authority moved to the core, and it gave no answer: no core daemon answers"
        )
    );
}

#[test]
fn a_browser_service_makes_the_profile_folder_private_and_sets_its_variables() {
    use std::os::unix::fs::PermissionsExt as _;
    let (h, env) = home("browser");
    h.service(
        "svcb",
        &json!({"kind": "mcp", "secrets": [], "browsers": ["chrome"],
                "mcp": {"command": "b", "args": ["--profile", "$KITH_BROWSER_PROFILE", "$KITH_BROWSER"]}}),
    );
    h.agent("echo", &["svcb"]);
    let mut t0 = tables();
    t0["grants"]["echo"] = json!({"svcb": "p1"});
    h.tables(&t0);
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(notes.len(), 0, "{notes:?}");
    let folder = h.0.join("home/.kith/browsers/echo");
    assert!(
        text.contains(&format!(
            "\"--profile\", \"{}\", \"chrome\"",
            path_str(&folder)
        )),
        "{text}"
    );
    let mode = std::fs::metadata(folder.parent().unwrap())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    // a browser the service can't drive: skipped, with the reason
    let mut t = t0;
    t["profiles"]["browser/echo"] = json!({"browser": "firefox"});
    t["grants"]["echo"] = json!({"svcb": "p1", "browser": "browser/echo"});
    h.tables(&t);
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(text, "{\"mcpServers\": {}}");
    assert_eq!(
        notes,
        [
            "kith-auth: svcb can't drive firefox, the browser of browser/echo (echo's profile; kith-auth browser)",
            "kith: echo: svcb skipped this run",
            "kith: echo: browser is granted but its service file is gone; skipped (kith echo connectors)"
        ]
    );
}

#[test]
fn a_keychain_value_is_read_through_the_security_tool_and_left_out_when_it_hangs_or_fails() {
    use std::os::unix::fs::PermissionsExt as _;
    let (h, mut env) = home("keychain");
    let mut t = tables();
    t["profiles"]["p1"]["TOKEN"] = json!("keychain:kith/p1#TOKEN");
    h.tables(&t);
    let stub = h.0.join("security");
    std::fs::write(&stub, "#!/bin/sh\n[ \"$1\" = find-generic-password ] && [ \"$2 $3 $4 $5 $6\" = \"-s kith/p1 -a TOKEN -w\" ] && echo value\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    env.insert("KITH_SECURITY_BIN".to_owned(), path_str(&stub));
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert!(text.contains("\"svca\""), "{text} {notes:?}");
    std::fs::write(&stub, "#!/bin/sh\nexit 44\n").unwrap();
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert_eq!(text, "{\"mcpServers\": {}}");
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].contains("TOKEN does not resolve (keychain:kith/p1#TOKEN;"),
        "{notes:?}"
    );
}

#[test]
fn a_keychain_reference_that_names_an_incarnation_resolves_like_any_other() {
    // O2a: a connector account's references are `keychain:kith/<profile>@<inc>#VAR`. Resolution splits on `#` only, so the
    // `@<inc>` is part of the Keychain service name; `exec` resolves through the same `resolve_ref` as `mcp-config`.
    use std::os::unix::fs::PermissionsExt as _;
    let (h, mut env) = home("keychain-inc");
    let mut t = tables();
    t["profiles"]["p1"]["TOKEN"] = json!("keychain:kith/p1@abcd1234#TOKEN");
    t["profile_incs"] = json!({"p1": "abcd1234"}); // a reference is read only while the profile has that incarnation
    h.tables(&t);
    let stub = h.0.join("security");
    std::fs::write(&stub, "#!/bin/sh\n[ \"$1\" = find-generic-password ] && [ \"$2 $3 $4 $5 $6\" = \"-s kith/p1@abcd1234 -a TOKEN -w\" ] && echo value\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    env.insert("KITH_SECURITY_BIN".to_owned(), path_str(&stub));
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert!(text.contains("\"svca\""), "{text} {notes:?}");
}

/// A stub `security` or `op` that runs this shell line.
fn stub(h: &Home, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let f = h.0.join(name);
    std::fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    path_str(&f)
}

#[test]
fn a_reference_of_another_incarnation_than_the_profile_has_is_refused() {
    // O2b (R-incRefs): a re-made account never reads the Keychain items of the one it replaced
    let (h, mut env) = home("stale-inc");
    let mut t = tables();
    t["profiles"]["p1"]["TOKEN"] = json!("keychain:kith/p1@abcd1234#TOKEN");
    t["profile_incs"] = json!({"p1": "abcd1234"});
    h.tables(&t);
    env.insert(
        "KITH_SECURITY_BIN".to_owned(),
        stub(&h, "security", "echo value"),
    );
    let (text, _) = config(&h, &env, &Starter::Script);
    assert!(text.contains("\"svca\""), "{text}");
    // the core re-made the account: its incarnation is another one now
    t["profile_incs"] = json!({"p1": "ffff0000"});
    h.tables(&t);
    let (text, notes) = config(&h, &env, &Starter::Script);
    assert!(!text.contains("\"svca\""), "{text}");
    assert_eq!(
        notes,
        [
            "kith-auth: p1: TOKEN does not resolve (keychain:kith/p1@abcd1234#TOKEN; kith-auth set p1 TOKEN)",
            "kith: echo: svca skipped this run, its secrets don't resolve (kith-auth ls)"
        ]
    );
    // a plain reference is incarnation 0: refused once the profile has one, fine while it has none
    t["profiles"]["p1"]["TOKEN"] = json!("keychain:kith/p1#TOKEN");
    h.tables(&t);
    assert!(!config(&h, &env, &Starter::Script).0.contains("\"svca\""));
    t.as_object_mut().unwrap().remove("profile_incs");
    h.tables(&t);
    assert!(config(&h, &env, &Starter::Script).0.contains("\"svca\""));
    // a reference to someone else's item is not the profile's to date
    t["profiles"]["p1"]["TOKEN"] = json!("keychain:other/thing@zzzz#TOKEN");
    t["profile_incs"] = json!({"p1": "abcd1234"});
    h.tables(&t);
    assert!(config(&h, &env, &Starter::Script).0.contains("\"svca\""));
}

#[test]
fn an_op_reference_is_read_by_op_with_the_service_account_token() {
    let (h, mut env) = home("op-ref");
    let mut t = tables();
    t["profiles"]["p1"]["TOKEN"] = json!("op:op://vault/item/field");
    h.tables(&t);
    let op = stub(
        &h,
        "op",
        "[ \"$1 $2 $3\" = \"read --no-newline op://vault/item/field\" ] && [ \"$OP_SERVICE_ACCOUNT_TOKEN\" = svc-token ] && printf value",
    );
    env.insert("KITH_OP_BIN".to_owned(), op);
    // no token profile: op runs without one and refuses
    assert!(!config(&h, &env, &Starter::Script).0.contains("\"svca\""));
    t["profiles"]["onepassword/default"] = json!({"OP_SERVICE_ACCOUNT_TOKEN": "env:OP_TOKEN"});
    h.tables(&t);
    env.insert("OP_TOKEN".to_owned(), "svc-token".to_owned());
    let (text, _) = config(&h, &env, &Starter::Script);
    assert!(text.contains("\"svca\""), "{text}");
    // anything but one op:// reference with no space is not run
    for bad in [
        "op:vault/item/field",
        "op:op://a b",
        "op:op://",
        "op:--help",
    ] {
        t["profiles"]["p1"]["TOKEN"] = json!(bad);
        h.tables(&t);
        assert!(
            !config(&h, &env, &Starter::Script).0.contains("\"svca\""),
            "{bad}"
        );
    }
}

#[test]
fn a_secret_var_in_an_argument_stays_as_written_whatever_the_run_has() {
    let (h, mut env) = home("keeps-var");
    h.service(
        "svca",
        &json!({
            "kind": "mcp", "secrets": ["TOKEN"],
            "mcp": {"command": "npx", "args": ["--token", "${TOKEN}", "$TOKEN", "--who", "$KITH_AGENT"], "env": {}}
        }),
    );
    env.insert("TOKEN".to_owned(), "env-leak".to_owned());
    let (text, _) = config(&h, &env, &Starter::Script);
    assert!(!text.contains("env-leak"), "{text}");
    assert!(
        text.contains("\"--token\", \"${TOKEN}\", \"$TOKEN\", \"--who\", \"echo\""),
        "{text}"
    );
}

#[test]
fn a_cut_person_s_grant_is_left_out_and_an_undo_brings_it_back() {
    let (h, mut env) = home("cut");
    let mut t = tables();
    t["grants"]["echo@sam"] = json!({"svca": "p1"});
    t["profiles"]["p1"]["person"] = json!("sam");
    t["people"]["sam"]["revoked"] = json!(true);
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert_eq!(made.config, json!({"mcpServers": {}}));
    assert_eq!(
        made.notes,
        ["kith: echo: svca left out this run: sam's access was removed"]
    );
    t["people"]["sam"]["revoked"] = json!(false);
    h.tables(&t);
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert!(made.config["mcpServers"]["svca"].is_object());
}

/// A guest's run (sam) of `echo` on the home of `home()`, with `t` as the tables.
fn guest_config(name: &str, t: &Value) -> (Value, Vec<String>) {
    config_for(name, "sam", t)
}

/// The same for whoever the run is for (a person, a bot or a room's id).
fn config_for(name: &str, person: &str, t: &Value) -> (Value, Vec<String>) {
    let (h, mut env) = home(name);
    h.tables(t);
    env.insert("KITH_PERSON".to_owned(), person.to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some(person.to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    (made.config, made.notes)
}

#[test]
fn a_guest_never_falls_back_to_the_agent_s_own_connector_row() {
    // guest-own-connectors I2 / G1: the owner's row holds p1 and sam has none, so nothing is even tried
    let (config, notes) = guest_config("fence-a", &tables());
    assert_eq!(config, json!({"mcpServers": {}}));
    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn a_guest_with_their_own_row_and_profile_gets_exactly_that_server() {
    let mut t = tables();
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    let (config, notes) = guest_config("own-a", &t);
    assert_eq!(notes, Vec::<String>::new());
    assert_eq!(
        config["mcpServers"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["svca"]
    );
    // a connector the package does not need, in the guest's row, is started too; the owner's row's is not
    let (h, mut env) = home("own-b");
    h.agent("echo", &[]);
    h.service("svcb", &svca());
    t["grants"]["echo@sam"] = json!({"svca": "p2", "svcb": "p2"});
    t["grants"]["echo"] = json!({"svca": "p1", "svcb": "p1", "svcc": "p1"});
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    let mut names: Vec<_> = made.config["mcpServers"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    names.sort();
    assert_eq!(names, ["svca", "svcb"]);
}

#[test]
fn a_need_the_guest_s_row_does_not_hold_is_not_tried() {
    // the row holds only svcb; echo needs svca, which the owner holds
    let (h, mut env) = home("own-c");
    h.service("svcb", &svca());
    let mut t = tables();
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svcb": "p2"});
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    proxy_services(&h);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    let names: Vec<_> = made.config["mcpServers"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(names, ["svcb"]);
}

#[test]
fn a_renamed_guest_run_under_an_old_id_gets_their_row() {
    let mut t = tables();
    t["people"]["sam"] = json!({"name": "Sam", "was": ["sammy"]});
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    let (config, notes) = config_for("own-d", "sammy", &t);
    assert!(
        config["mcpServers"]["svca"].is_object(),
        "{config} {notes:?}"
    );
}

#[test]
fn an_owner_run_refuses_a_profile_that_is_a_guest_s() {
    // G6: the owner's row naming sam's account, with the run for the owner
    let mut t = tables();
    t["profiles"]["p1"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    let (config, notes) = config_for("g6-a", "kai", &t);
    assert_eq!(config, json!({"mcpServers": {}}));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("left out this run"), "{notes:?}");
    // the owner's own, a shared and an unowned profile still start
    for person in [json!("kai"), json!("*"), Value::Null] {
        let mut t = tables();
        t["profiles"]["p1"] = json!({"TOKEN": "env:SVC_TOKEN", "person": person});
        let (config, notes) = config_for("g6-b", "kai", &t);
        assert!(
            config["mcpServers"]["svca"].is_object(),
            "{person} {notes:?}"
        );
    }
}

#[test]
fn a_guest_row_naming_someone_else_s_or_a_shared_profile_is_refused() {
    // the owner's, another guest's, a shared and a lent profile, and one with no person at all
    for (person, with) in [
        (json!("kai"), json!([])),
        (json!("pat"), json!([])),
        (json!("*"), json!([])),
        (json!("kai"), json!(["sam"])),
        (Value::Null, json!([])),
    ] {
        let mut t = tables();
        t["profiles"]["p1"] = json!({"TOKEN": "env:SVC_TOKEN", "person": person, "with": with});
        t["grants"]["echo@sam"] = json!({"svca": "p1"});
        let (config, notes) = guest_config("fence-c", &t);
        assert_eq!(config, json!({"mcpServers": {}}), "{person} {with}");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("left out this run"), "{notes:?}");
    }
}

#[test]
fn a_guest_s_own_profile_under_an_old_id_is_their_own() {
    // the profile's person is the first id, the run's person the one now
    let mut t = tables();
    t["people"]["sam"] = json!({"name": "Sam", "was": ["sammy"]});
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sammy"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    let (config, notes) = guest_config("fence-b", &t);
    assert!(
        config["mcpServers"]["svca"].is_object(),
        "{config} {notes:?}"
    );
}

#[test]
fn a_service_that_is_no_connector_keeps_the_fallback_for_a_guest() {
    // a key or a login a guest's run uses through the agent (a cli service) is not fenced
    let (h, mut env) = home("fence-cli");
    h.service("svcb", &json!({"kind": "cli", "secrets": ["TOKEN"]}));
    let mut t = tables();
    t["grants"]["echo"]["svcb"] = json!("p1");
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let tbl = super::authority::Authority::open(&c)
        .unwrap()
        .tables()
        .unwrap();
    let s = super::session::Session::new(&c, &tbl, env);
    assert_eq!(
        s.granted("echo", "svcb", None).unwrap().0.as_deref(),
        Some("p1")
    );
    // a connector, and a service with no file, are
    assert!(s.granted("echo", "svca", None).unwrap().2);
    assert!(s.granted("echo", "nofile", None).unwrap().2);
}

#[test]
fn bots_and_rooms_never_get_a_connector_account_from_the_agent_s_row_or_anyone_else_s() {
    // decision 5: a bot of the owner, a bot of a guest and a room's run each get nothing from the owner's row (p1), and a
    // row of their own that names the owner's or their guest's profile is refused too
    for (run, parent) in [("kbot", "kai"), ("sbot", "sam"), ("room-7", "")] {
        let mut t = tables();
        t["people"][run] = if parent.is_empty() {
            json!({})
        } else {
            json!({"bot_of": parent})
        };
        let (config, notes) = config_for("bots-a", run, &t);
        assert_eq!(config, json!({"mcpServers": {}}), "{run}");
        assert_eq!(notes, Vec::<String>::new(), "{run}");
        for profile in ["p1", "p2"] {
            let mut t = t.clone();
            t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
            t["grants"][format!("echo@{run}")] = json!({"svca": profile});
            let (config, notes) = config_for("bots-b", run, &t);
            assert_eq!(config, json!({"mcpServers": {}}), "{run} {profile}");
            assert_eq!(notes, Vec::<String>::new(), "{run} {profile}");
        }
    }
}

#[test]
fn a_guest_starts_nothing_while_the_switch_is_off_or_for_a_server_that_skips_the_host() {
    // the row and the profile are theirs, but the share's own_accounts is off (absent, null, false): nothing starts
    for off in [None, Some(Value::Null), Some(json!(false))] {
        let mut t = tables();
        t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
        t["grants"]["echo@sam"] = json!({"svca": "p2"});
        if let Some(v) = off.clone() {
            t["members"]["echo"]["sam"]["own_accounts"] = v;
        } else {
            t["members"]["echo"]["sam"] = json!({});
        }
        let (config, notes) = config_for("sw-off", "sam", &t);
        assert_eq!(config, json!({"mcpServers": {}}), "{off:?}");
        assert_eq!(notes, Vec::<String>::new(), "{off:?}");
    }
    // on, but the server is a key-injected stdio one (no per-call check): left out with a note
    let (h, mut env) = home("sw-stdio");
    let mut t = tables();
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    h.tables(&t);
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let made = mcp_config(&c, &env, "echo", &Starter::Script).unwrap();
    assert_eq!(made.config, json!({"mcpServers": {}}));
    assert_eq!(made.notes.len(), 1, "{:?}", made.notes);
    assert!(
        made.notes[0].contains("does not go through the host"),
        "{:?}",
        made.notes
    );
}

/// The host's file for a connector only a guest holds: the owner never connected it, so it serves no owner run.
#[test]
fn a_file_written_for_a_guest_serves_that_guest_and_nobody_else() {
    let mut t = tables();
    t["people"]["pat"] = json!({"name": "Pat"});
    t["people"]["sam-bot"] = json!({"bot_of": "sam"});
    // the owner's own bot, with no row of its own
    t["people"]["kai-bot"] = json!({"bot_of": "kai"});
    t["members"]["echo"]["pat"] = json!({"own_accounts": true});
    t["profiles"]["composio-googledrive/g-1"] = json!({"person": "sam", "by_person": true});
    t["grants"]["echo@sam"] = json!({"composio-googledrive": "composio-googledrive/g-1"});
    // a row the owner was left with from a connection of their own that is gone, and its profile as `connect` makes it
    t["profiles"]["composio-googledrive/host"] = json!({"store": "host"});
    t["grants"]["echo"] = json!({"composio-googledrive": "composio-googledrive/host"});
    let file = json!({
        "kind": "mcp",
        "secrets": [],
        "connector": {"id": "composio-googledrive", "kind": "composio", "guestOnly": true},
        "mcp": {"command": "kith", "args": ["serve", "mcp", "composio", "--connector", "composio-googledrive"]}
    });
    let run_on = |t: &Value, name: &str, person: Option<&str>| {
        let h = Home::new(name);
        h.agent("echo", &[]);
        h.service("composio-googledrive", &file);
        h.tables(t);
        let mut env = h.env();
        let mut c = h.ctx();
        if let Some(p) = person {
            env.insert("KITH_PERSON".to_owned(), p.to_owned());
            c.person = Some(p.to_owned());
        }
        mcp_config(&c, &env, "echo", &Starter::Script)
            .unwrap()
            .config["mcpServers"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    let run = |name: &str, person: Option<&str>| run_on(&t, name, person);
    assert_eq!(run("guest-only-sam", Some("sam")), ["composio-googledrive"]);
    for (name, person) in [
        ("guest-only-owner", None),
        ("guest-only-kai", Some("kai")),
        ("guest-only-pat", Some("pat")),
        ("guest-only-bot", Some("sam-bot")),
        ("guest-only-kai-bot", Some("kai-bot")),
        ("guest-only-room", Some("room-1")),
    ] {
        assert_eq!(run(name, person), Vec::<String>::new(), "{person:?}");
    }
    // the agent is taken away from sam while pat's account keeps the file there
    let mut unshared = t.clone();
    unshared["members"]["echo"] = json!({"pat": {"own_accounts": true}});
    unshared["profiles"]["composio-googledrive/g-2"] = json!({"person": "pat", "by_person": true});
    unshared["grants"]["echo@pat"] = json!({"composio-googledrive": "composio-googledrive/g-2"});
    assert_eq!(
        run_on(&unshared, "guest-only-unshared", Some("sam")),
        Vec::<String>::new()
    );
    assert_eq!(
        run_on(&unshared, "guest-only-still-pat", Some("pat")),
        ["composio-googledrive"]
    );
}
