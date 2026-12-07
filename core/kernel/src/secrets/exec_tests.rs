#![allow(clippy::unwrap_used)]

use serde_json::json;

use super::authority::test_client;
use super::exec::{prepare, run};
use super::kit::{Fake, Home, NOTE, path_str, svca, tables};
use super::session::Env;

fn home(name: &str) -> (Home, Env) {
    let h = Home::new(name);
    h.agent("echo", &["svca"]);
    h.service("svca", &svca());
    h.tables(&tables());
    let mut env = h.env();
    env.insert("SVC_TOKEN".to_owned(), "tok".to_owned());
    (h, env)
}

fn cmd() -> Vec<String> {
    vec!["env".to_owned()]
}

#[test]
fn the_server_gets_its_settings_and_secrets_and_one_line_goes_to_the_log() {
    let (h, mut env) = home("exec");
    env.insert("KITH_AGENT".to_owned(), "other".to_owned());
    env.insert("KITH_PERSON".to_owned(), String::new());
    let s = prepare(&h.ctx(), env, "echo", "svca", &cmd()).unwrap();
    assert_eq!(s.cmd, ["env"]);
    // what the run had, then the service's settings (expanded) and the secret; the owner's run is not scrubbed
    assert_eq!(s.env["TOKEN"], "tok");
    assert_eq!(s.env["WHO"], "agent-echo");
    assert_eq!(s.env["SVC_TOKEN"], "tok");
    assert_eq!(
        s.env["KITH_AGENT"], "other",
        "the child inherits the run's own environment, not the edits of settings()"
    );
    assert_eq!(s.cwd, None);
    // the line: time, how, service, profile, for, run (the agent settings() named), the parent, the person
    let fields: Vec<&str> = s.audit.trim_end_matches('\n').split('\t').collect();
    assert_eq!(fields.len(), 8, "{:?}", s.audit);
    assert_eq!(&fields[1..5], ["exec", "svca", "p1", "for=echo"]);
    assert_eq!(fields[5], "run=echo");
    assert!(fields[6].starts_with("ppid="), "{}", fields[6]);
    assert_eq!(fields[7], "person=owner");
    assert_eq!(fields[0].len(), 19, "{}", fields[0]);
    assert!(s.audit.ends_with('\n'));
}

#[test]
fn a_refusal_is_exit_1_with_the_script_s_words() {
    let (h, env) = home("refuse");
    let ask =
        |env: Env, agent: &str, svc: &str| prepare(&h.ctx(), env, agent, svc, &cmd()).unwrap_err();
    let d = ask(env.clone(), "", "svca");
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "who is asking for svca? (KITH_AGENT is not set; tools pass --for <agent>)"
        )
    );
    let d = ask(env.clone(), "echo", "svcz");
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "echo has no grant for svcz (kith-auth grant echo svcz <profile>)"
        )
    );
    let mut t = tables();
    t["grants"]["echo"]["svcz"] = json!("p1");
    h.tables(&t);
    let d = ask(env.clone(), "echo", "svcz");
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "no service 'svcz' (kernel/services/, or an agent's services/)"
        )
    );
    let mut bare = env.clone();
    bare.remove("SVC_TOKEN");
    let d = ask(bare, "echo", "svca");
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "p1: TOKEN does not resolve (env:SVC_TOKEN; kith-auth set p1 TOKEN)"
        )
    );
    let mut t = tables();
    t["profiles"] = json!({});
    h.tables(&t);
    let d = ask(env, "echo", "svca");
    assert_eq!(d.msg, format!("no profile 'p1' in {}", path_str(&h.auth())));
}

#[test]
fn a_guest_s_server_loses_what_leads_into_their_folders() {
    let (h, mut env) = home("scrub");
    let files = h.agents().join("echo/files/people/sam");
    std::fs::create_dir_all(&files).unwrap();
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    env.insert("LEAD".to_owned(), path_str(&files.join("bin")));
    env.insert(
        "PATHISH".to_owned(),
        format!("/usr/bin:{}", path_str(&files.join("x"))),
    );
    env.insert("GRANTED".to_owned(), "/granted/dir/tool".to_owned());
    env.insert("FINE".to_owned(), "/usr/bin".to_owned());
    // a profile of their own, and a row that was granted a folder to write
    let mut t = tables();
    t["profiles"]["p2"] = json!({"TOKEN": "env:SVC_TOKEN", "person": "sam"});
    t["grants"]["echo@sam"] = json!({"svca": "p2"});
    t["members"]["echo"]["sam"] = json!({"access": {"write": ["/granted/dir"]}});
    h.tables(&t);
    let mut c = h.ctx();
    c.person = Some("sam".to_owned());
    let s = prepare(&c, env, "echo", "svca", &cmd()).unwrap();
    assert!(!s.env.contains_key("LEAD"));
    assert!(
        !s.env.contains_key("PATHISH"),
        "one entry of a list is enough"
    );
    assert!(
        !s.env.contains_key("GRANTED"),
        "a folder granted for writing counts"
    );
    assert_eq!(s.env["FINE"], "/usr/bin");
    assert_eq!(s.env["TOKEN"], "tok");
    assert!(s.env.contains_key("PWD"));
    assert!(s.audit.contains("\tperson=sam\n"), "{}", s.audit);
}

#[test]
fn on_the_tombstone_the_tables_are_the_core_s() {
    let (h, env) = home("tombstone");
    h.write("home/.kith/secrets/auth.json", NOTE);
    let fake = Fake::answering(json!({"auth": tables()}));
    test_client(fake.clone(), h.auth());
    let s = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap();
    assert_eq!(s.env["TOKEN"], "tok");
    assert_eq!(fake.asked().len(), 1);
    // no core: refused before any secret is read
    test_client(Fake::failing(false, "no core daemon answers"), h.auth());
    let d = prepare(&h.ctx(), env, "echo", "svca", &cmd()).unwrap_err();
    assert_eq!(d.code, 3);
}

fn words(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_command_line_is_the_scripts() {
    let (h, _) = home("usage");
    let c = h.ctx();
    for (a, code, msg) in [
        (
            words(&["svca"]),
            2,
            "exec [--for AGENT] <service> -- CMD...",
        ),
        (
            words(&["svca", "env"]),
            2,
            "exec [--for AGENT] <service> -- CMD...",
        ),
        (
            words(&["svca", "--"]),
            2,
            "exec [--for AGENT] <service> -- CMD...",
        ),
        (
            words(&["--for"]),
            2,
            "exec [--for AGENT] <service> -- CMD...",
        ),
        (
            words(&["--for", "echo", "--secret", "rs_1", "--", "env"]),
            2,
            "exec --secret is not in this program: use kith-auth exec --secret",
        ),
    ] {
        let d = run(&c, &a).map(|_| ()).unwrap_err();
        assert_eq!((d.code, d.msg.as_str()), (code, msg), "{a:?}");
    }
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_server_gets_its_account_name_and_var_args_are_filled_at_spawn() {
    let (h, mut env) = home("exec-vars");
    env.insert("KITH_CONNECTOR_PROFILE".to_owned(), "spoofed/x".to_owned());
    let c = args(&[
        "env",
        "--token",
        "${TOKEN}",
        "${WHO}-${TOKEN}",
        "$${TOKEN}",
        "$TOKEN",
        "${a-b}",
    ]);
    let s = prepare(&h.ctx(), env, "echo", "svca", &c).unwrap();
    assert_eq!(
        s.cmd,
        [
            "env",
            "--token",
            "tok",
            "agent-echo-tok",
            "${TOKEN}",
            "$TOKEN",
            "${a-b}"
        ]
    );
    assert_eq!(
        s.env["KITH_CONNECTOR_PROFILE"], "p1",
        "a name, and the run's own is replaced"
    );
}

#[test]
fn an_unknown_var_arg_is_refused_by_name() {
    let (h, env) = home("exec-unknown");
    let d = prepare(&h.ctx(), env, "echo", "svca", &args(&["env", "${NOPE}"])).unwrap_err();
    assert_eq!(d.code, 1);
    assert!(
        d.msg.contains("${NOPE}") && !d.msg.contains("tok"),
        "{}",
        d.msg
    );
}

#[test]
fn a_cut_person_s_grant_starts_nothing_and_an_undo_starts_it_again() {
    let (h, mut env) = home("exec-cut");
    env.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    let mut t = tables();
    t["grants"]["echo@sam"] = json!({"svca": "p1"});
    t["profiles"]["p1"]["person"] = json!("sam"); // a connector runs on the guest's own profile only
    t["people"]["sam"]["revoked"] = json!(true);
    h.tables(&t);
    let d = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap_err();
    assert_eq!((d.code, d.msg.as_str()), (1, "sam's access was removed"));
    t["people"]["sam"]["revoked"] = json!(false);
    h.tables(&t);
    assert!(prepare(&h.ctx(), env, "echo", "svca", &cmd()).is_ok());
}

#[test]
fn an_optional_name_is_filled_at_the_profile_s_incarnation_skipped_when_absent_or_stale_and_refused_when_it_does_not_resolve()
 {
    // O5K MUST 3, in step with kith-auth's `secrets(optional=True)`
    let (h, mut env) = home("optional");
    let mut spec = svca();
    spec["optional"] = json!(["LATE"]);
    h.service("svca", &spec);
    env.insert("SVC_LATE".to_owned(), "late".to_owned());
    let with = |profiles: serde_json::Value, incs: Option<serde_json::Value>| {
        let mut t = tables();
        t["profiles"] = json!({ "p1": profiles });
        if let Some(i) = incs {
            t["profile_incs"] = i;
        }
        h.tables(&t);
    };
    // the profile holds a reference of its current incarnation: filled, after the required names
    with(
        json!({"TOKEN": "env:SVC_TOKEN", "LATE": "env:SVC_LATE"}),
        None,
    );
    let s = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap();
    assert_eq!(
        (s.env["TOKEN"].as_str(), s.env["LATE"].as_str()),
        ("tok", "late")
    );
    // none: the name is skipped and the run starts as before
    with(json!({"TOKEN": "env:SVC_TOKEN"}), None);
    let s = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap();
    assert_eq!(s.env["TOKEN"], "tok");
    assert!(!s.env.contains_key("LATE"));
    // a reference of another incarnation than the profile has now: skipped, never read
    with(
        json!({"TOKEN": "env:SVC_TOKEN", "LATE": "keychain:kith/p1@aaaa1111#LATE"}),
        Some(json!({"p1": "bbbb2222"})),
    );
    let s = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap();
    assert!(!s.env.contains_key("LATE"));
    // this incarnation's reference that does not resolve: refused, like a required name
    with(
        json!({"TOKEN": "env:SVC_TOKEN", "LATE": "env:SVC_MISSING"}),
        None,
    );
    let d = prepare(&h.ctx(), env.clone(), "echo", "svca", &cmd()).unwrap_err();
    assert_eq!(
        (d.code, d.msg.as_str()),
        (
            1,
            "p1: LATE does not resolve (env:SVC_MISSING; kith-auth set p1 LATE)"
        )
    );
    // the required name still refuses on its own
    with(json!({"LATE": "env:SVC_LATE"}), None);
    let d = prepare(&h.ctx(), env, "echo", "svca", &cmd()).unwrap_err();
    assert!(d.msg.contains("TOKEN does not resolve"), "{}", d.msg);
}

#[test]
fn a_step_gets_the_grant_through_the_same_logic_and_only_for_the_owner() {
    use super::exec::{StepRefusal, step_grant};
    let (h, env) = home("step");
    // the fixed environment is the whole environment: nothing else of the caller comes through
    let g = step_grant(&h.ctx(), env.clone(), "echo", "svca").unwrap();
    assert_eq!(g.profile, "p1");
    assert_eq!(g.own["TOKEN"], "tok");
    assert_eq!(g.own["WHO"], "agent-echo");
    assert_eq!(
        g.own.len(),
        2,
        "the settings and the secrets, nothing of the run: {:?}",
        g.own.keys()
    );
    assert_eq!(g.secrets, ["tok"]);
    let log = std::fs::read_to_string(h.auth().with_file_name("auth.log")).unwrap();
    assert!(
        log.contains("\tstep\tsvca\tp1\tfor=echo\trun=echo\t"),
        "{log}"
    );
    assert!(!log.contains("tok\n") && !log.contains("=tok"), "{log}");
    // not granted: nothing is read, nothing is logged
    let before = log.len();
    let r = step_grant(&h.ctx(), env.clone(), "echo", "svcz").unwrap_err();
    assert!(
        matches!(&r, StepRefusal::NotGranted(w) if w.contains("has no grant for svcz")),
        "{r:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.auth().with_file_name("auth.log"))
            .unwrap()
            .len(),
        before
    );
    // a secret that does not resolve is a failure of the start, not a missing grant
    let mut bare = env.clone();
    bare.remove("SVC_TOKEN");
    let r = step_grant(&h.ctx(), bare, "echo", "svca").unwrap_err();
    assert!(
        matches!(&r, StepRefusal::Failed(w) if w.contains("TOKEN does not resolve")),
        "{r:?}"
    );
    // a person's run is never a step's: the owner only
    let mut as_sam = env;
    as_sam.insert("KITH_PERSON".to_owned(), "sam".to_owned());
    let r = step_grant(&h.ctx(), as_sam, "echo", "svca").unwrap_err();
    assert!(
        matches!(&r, StepRefusal::NotGranted(w) if w.contains("owner only")),
        "{r:?}"
    );
}
