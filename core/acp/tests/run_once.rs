//! run_once against the fake ACP agent (kernel/tests/fakes/fake-acp-agent).
#![cfg(unix)]

use kith_acp::{Failure, FailureKind, RunSpec, depleted, needs_sign_in, run_once, run_once_spent};
use serde_json::json;
use std::time::Duration;

fn fake() -> String {
    format!(
        "python3 '{}/../../kernel/tests/fakes/fake-acp-agent'",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn spec(env: &[(&str, &str)]) -> RunSpec {
    RunSpec {
        command: fake(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        dirs: Vec::new(),
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        model: None,
        modes: Vec::new(),
        mcp_servers: json!([]),
        task: "say hi".into(),
        timeout: Duration::from_secs(20),
        approve: false,
        ..RunSpec::default()
    }
}

#[tokio::test]
async fn a_run_returns_the_text_stop_reason_usage_and_cost() {
    let out = run_once(spec(&[("FAKE_ACP_COST", "0.0123")]))
        .await
        .unwrap();
    assert_eq!(out.text, "echo: say hi");
    assert_eq!(out.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(out.session_id, "fake-session-1");
    assert_eq!(out.cost_usd, Some(0.0123));
    let u = out.usage.unwrap();
    assert_eq!((u.input, u.output, u.cache_read), (10, 5, 2));
}

#[tokio::test]
async fn an_engine_that_reports_no_cost_gives_none() {
    assert_eq!(run_once(spec(&[])).await.unwrap().cost_usd, None);
}

#[tokio::test]
async fn the_model_and_mcp_servers_reach_the_session() {
    let log = std::env::temp_dir().join(format!("kith-acp-log-{}", std::process::id()));
    let mut s = spec(&[("FAKE_ACP_LOG", log.to_str().unwrap())]);
    s.model = Some("fast-1".into());
    s.mcp_servers = json!([{"name": "m", "command": "x", "args": [], "env": []}]);
    run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    assert!(text.contains(r#""modelId": "fast-1""#), "{text}");
    assert!(text.contains(r#""name": "m""#), "{text}");
}

/// What an agent listing `listed` got for a run asking `modes`: the run's answer or error, the `session/set_mode` ids,
/// and whether the task was sent.
async fn mode_run(
    name: &str,
    listed: &str,
    modes: &[&str],
    approve: bool,
) -> (Result<String, String>, Vec<String>, bool) {
    let log = std::env::temp_dir().join(format!("kith-acp-{name}-{}", std::process::id()));
    let mut s = spec(&[
        ("FAKE_ACP_LOG", log.to_str().unwrap()),
        ("FAKE_ACP_MODES", listed),
    ]);
    s.modes = modes.iter().map(|m| (*m).to_owned()).collect();
    s.approve = approve;
    let out = run_once(s)
        .await
        .map(|o| o.text)
        .map_err(|e| format!("{e:#}"));
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    let sent: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let set = sent
        .iter()
        .filter(|m| m["method"] == "session/set_mode")
        .map(|m| m["params"]["modeId"].as_str().unwrap().to_owned())
        .collect();
    let prompted = sent.iter().any(|m| m["method"] == "session/prompt");
    (out, set, prompted)
}

/// The `session/set_mode` ids of a run that answered.
async fn modes_set(name: &str, listed: &str, modes: &[&str]) -> Vec<String> {
    let (out, set, _) = mode_run(name, listed, modes, false).await;
    assert_eq!(out.unwrap(), "echo: say hi");
    set
}

#[tokio::test]
async fn the_session_is_set_to_the_first_asked_mode_the_agent_lists() {
    let listed = "agent,read-only,workspace-write,agent-full-access";
    assert_eq!(
        modes_set("mode-full", listed, &["agent-full-access", "full-access"]).await,
        ["agent-full-access"]
    );
    assert_eq!(
        modes_set(
            "mode-older",
            "auto,full-access",
            &["agent-full-access", "full-access"]
        )
        .await,
        ["full-access"]
    );
}

#[tokio::test]
async fn a_run_whose_agent_lists_none_of_the_modes_is_not_sent() {
    for (name, listed) in [("mode-none", "agent"), ("mode-unlisted", "")] {
        let (out, set, prompted) = mode_run(name, listed, &["workspace-write"], false).await;
        assert!(
            out.as_ref()
                .is_err_and(|e| e.contains("none of the session modes workspace-write")),
            "{out:?}"
        );
        assert!(set.is_empty() && !prompted, "{name}");
    }
}

#[tokio::test]
async fn an_approved_run_whose_agent_lists_none_of_the_modes_runs_as_it_started() {
    let (out, set, prompted) =
        mode_run("mode-none-ok", "agent", &["agent-full-access"], true).await;
    assert_eq!(out.unwrap(), "echo: say hi");
    assert!(set.is_empty() && prompted);
    assert!(
        modes_set("mode-unasked", "agent,workspace-write", &[])
            .await
            .is_empty()
    );
}

/// The params the agent got in `session/new` for a run with these extra folders.
async fn session_new_params(name: &str, takes_dirs: bool) -> serde_json::Value {
    let log = std::env::temp_dir().join(format!("kith-acp-{name}-{}", std::process::id()));
    let mut env = vec![("FAKE_ACP_LOG", log.to_str().unwrap())];
    if takes_dirs {
        env.push(("FAKE_ACP_DIRS", "1"));
    }
    let mut s = spec(&env);
    s.dirs = vec!["/work/notes".to_owned()];
    run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    text.lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|m| m["method"] == "session/new")
        .unwrap()["params"]
        .clone()
}

#[tokio::test]
async fn extra_folders_reach_an_agent_that_takes_them() {
    let p = session_new_params("dirs-yes", true).await;
    assert_eq!(p["additionalDirectories"], json!(["/work/notes"]));
}

#[tokio::test]
async fn extra_folders_are_left_out_for_an_agent_that_does_not_say_it_takes_them() {
    let p = session_new_params("dirs-no", false).await;
    assert!(p.get("additionalDirectories").is_none(), "{p}");
}

#[tokio::test]
async fn a_signed_out_engine_is_a_sign_in_need() {
    let e = run_once(spec(&[("FAKE_ACP_MODE", "signin")]))
        .await
        .unwrap_err();
    assert!(needs_sign_in(&e), "{e:#}");
}

#[tokio::test]
async fn a_spent_plan_is_depletion_with_its_reset_time() {
    let e = run_once(spec(&[("FAKE_ACP_MODE", "depleted")]))
        .await
        .unwrap_err();
    assert_eq!(depleted(&e).and_then(|d| d.resets_at), Some(1_790_000_000));
}

#[tokio::test]
async fn a_throttle_is_not_depletion() {
    let e = run_once(spec(&[("FAKE_ACP_MODE", "throttled")]))
        .await
        .unwrap_err();
    assert!(depleted(&e).is_none());
    assert!(kith_acp::throttled(&e));
}

#[tokio::test]
async fn an_engine_that_dies_says_why() {
    let e = run_once(spec(&[("FAKE_ACP_MODE", "crash")]))
        .await
        .unwrap_err();
    assert_eq!(
        e.downcast_ref::<Failure>().map(|f| f.kind),
        Some(FailureKind::Exited)
    );
    assert!(format!("{e:#}").contains("out of memory"), "{e:#}");
}

#[tokio::test]
async fn an_engine_that_answers_and_exits_at_once_still_gives_its_answer_usage_and_cost() {
    for _ in 0..5 {
        let out = run_once(spec(&[
            ("FAKE_ACP_MODE", "answer-exit"),
            ("FAKE_ACP_COST", "0.5"),
        ]))
        .await
        .unwrap();
        assert_eq!(out.text, "echo: say hi");
        assert_eq!(out.cost_usd, Some(0.5));
        assert_eq!(out.usage.unwrap().output, 5);
    }
}

#[tokio::test]
async fn a_crash_reports_the_cost_seen_so_far() {
    let (result, spent) = run_once_spent(spec(&[
        ("FAKE_ACP_MODE", "crash"),
        ("FAKE_ACP_COST", "0.25"),
    ]))
    .await;
    assert!(result.is_err());
    assert_eq!(spent, Some(0.25));
    let (_, none) = run_once_spent(spec(&[("FAKE_ACP_MODE", "crash")])).await;
    assert_eq!(none, None);
}

#[tokio::test]
async fn a_timeout_kills_the_engine() {
    let pidfile = std::env::temp_dir().join(format!("kith-acp-pid-{}", std::process::id()));
    let mut s = spec(&[
        ("FAKE_ACP_MODE", "hang"),
        ("FAKE_ACP_PIDFILE", pidfile.to_str().unwrap()),
    ]);
    s.timeout = Duration::from_secs(2);
    let e = run_once(s).await.unwrap_err();
    assert_eq!(
        e.downcast_ref::<Failure>().map(|f| f.kind),
        Some(FailureKind::Timeout),
        "{e:#}"
    );
    let pid: i32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _ = std::fs::remove_file(&pidfile);
    // run_once returns only once the agent is stopped: no orphan is left.
    // SAFETY: signal 0 only asks whether the process exists.
    assert_ne!(
        unsafe { libc::kill(pid, 0) },
        0,
        "the engine outlived the run"
    );
}

fn log_of(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("kith-acp-{name}-{}", std::process::id()))
}

#[tokio::test]
async fn a_resumed_run_loads_the_session_and_leaves_its_history_out_of_the_answer() {
    let log = log_of("resume");
    let mut s = spec(&[
        ("FAKE_ACP_LOAD", "1"),
        ("FAKE_ACP_LOG", log.to_str().unwrap()),
    ]);
    s.resume = Some("old-session".into());
    s.task = "note".into();
    s.fresh_task = Some("instructions and note".into());
    let out = run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    assert_eq!(out.text, "echo: note");
    assert_eq!(out.session_id, "old-session");
    assert!(
        text.contains("session/load") && !text.contains("session/new"),
        "{text}"
    );
}

#[tokio::test]
async fn an_agent_that_cannot_load_gets_a_new_session_and_the_fresh_task() {
    let mut s = spec(&[]);
    s.resume = Some("old-session".into());
    s.task = "note".into();
    s.fresh_task = Some("instructions and note".into());
    let out = run_once(s).await.unwrap();
    assert_eq!(out.text, "echo: instructions and note");
    assert_eq!(out.session_id, "fake-session-1");
}

#[tokio::test]
async fn a_session_the_agent_answers_null_for_starts_a_new_one_with_the_fresh_task_and_modes() {
    // Hermes answers session/load with null for a session it did not make over ACP, and lists no modes for it.
    let log = log_of("load-null");
    let mut s = spec(&[
        ("FAKE_ACP_LOAD", "null"),
        ("FAKE_ACP_MODES", "default,dont_ask"),
        ("FAKE_ACP_LOG", log.to_str().unwrap()),
    ]);
    s.resume = Some("20261125_120215_302121".into());
    s.modes = vec!["dont_ask".into()];
    s.approve = true;
    s.task = "note".into();
    s.fresh_task = Some("instructions and note".into());
    let out = run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    assert_eq!(out.text, "echo: instructions and note");
    assert_eq!(out.session_id, "fake-session-1");
    assert!(
        text.contains("session/load") && text.contains("session/new") && text.contains("dont_ask"),
        "{text}"
    );
    // The id goes out once, in the load: the new session does not carry it.
    assert_eq!(text.matches("20261125_120215_302121").count(), 1, "{text}");
}

#[tokio::test]
async fn a_session_the_agent_answers_an_empty_object_for_starts_a_new_one_with_the_fresh_task_and_modes()
 {
    // Hermes answers session/load with null (an empty object over the wire) for a session it did not make over ACP, and lists no modes for it.
    let log = log_of("load-empty");
    let mut s = spec(&[
        ("FAKE_ACP_LOAD", "empty"),
        ("FAKE_ACP_MODES", "default,dont_ask"),
        ("FAKE_ACP_LOG", log.to_str().unwrap()),
    ]);
    s.resume = Some("20261125_120215_302121".into());
    s.modes = vec!["dont_ask".into()];
    s.approve = true;
    s.task = "note".into();
    s.fresh_task = Some("instructions and note".into());
    let out = run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    assert_eq!(out.text, "echo: instructions and note");
    assert_eq!(out.session_id, "fake-session-1");
    assert!(
        text.contains("session/load") && text.contains("session/new") && text.contains("dont_ask"),
        "{text}"
    );
    // The id goes out once, in the load: the new session does not carry it.
    assert_eq!(text.matches("20261125_120215_302121").count(), 1, "{text}");
}

#[tokio::test]
async fn effort_goes_through_a_thought_level_option_when_the_agent_has_one() {
    let log = log_of("effort");
    let mut s = spec(&[
        ("FAKE_ACP_EFFORT", "low,high"),
        ("FAKE_ACP_LOG", log.to_str().unwrap()),
    ]);
    s.effort = Some("high".into());
    run_once(s).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_file(&log);
    assert!(
        text.contains("session/set_config_option") && text.contains(r#""value": "high""#),
        "{text}"
    );
}

/// `max` is judged against the levels of the model the run switched to, not of the one the session started on.
#[tokio::test]
async fn effort_is_chosen_from_the_options_the_model_change_returned() {
    for (after, sent) in [("low,xhigh", "xhigh"), ("low,max", "max")] {
        let log = log_of(&format!("effort-after-{sent}"));
        let mut s = spec(&[
            ("FAKE_ACP_EFFORT", "low"),
            ("FAKE_ACP_EFFORT_AFTER_MODEL", after),
            ("FAKE_ACP_LOG", log.to_str().unwrap()),
        ]);
        s.model = Some("m2".into());
        s.effort = Some("max".into());
        run_once(s).await.unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_file(&log);
        assert!(text.contains(&format!(r#""value": "{sent}""#)), "{text}");
    }
}

#[tokio::test]
async fn a_stop_ends_the_run_and_the_engine_with_it() {
    let pidfile = log_of("stop-pid");
    let s = spec(&[
        ("FAKE_ACP_MODE", "hang"),
        ("FAKE_ACP_PIDFILE", pidfile.to_str().unwrap()),
    ]);
    let stop = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    let (result, _) = kith_acp::run_once_until(s, stop).await;
    assert!(result.is_err());
    let pid: i32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _ = std::fs::remove_file(&pidfile);
    // SAFETY: signal 0 only asks whether the process exists.
    assert_ne!(
        unsafe { libc::kill(pid, 0) },
        0,
        "the engine outlived the run"
    );
}

/// Hermes (`hermes acp`) lists these three: edit-approval policies only. Kith asks `dont_ask` for an approved run; a run
/// without approval is refused before it gets here (engines::holds).
const HERMES_MODES: &str = "default,accept_edits,dont_ask";

#[tokio::test]
async fn hermes_dont_ask_is_set_for_an_approved_run() {
    let (out, set, prompted) = mode_run("hermes-full", HERMES_MODES, &["dont_ask"], true).await;
    assert_eq!(out.unwrap(), "echo: say hi");
    assert_eq!(set, ["dont_ask"]);
    assert!(prompted);
}

#[tokio::test]
async fn a_hermes_that_lists_no_modes_stops_a_run_without_approve_before_the_task() {
    let (out, set, prompted) = mode_run("hermes-none", "", &["dont_ask"], false).await;
    assert!(
        out.as_ref()
            .is_err_and(|e| e.contains("none of the session modes dont_ask")),
        "{out:?}"
    );
    assert!(set.is_empty() && !prompted);
}

/// What a run answers an ask with: the agent reports `call` (a `tool_call` update, or none), then asks with `request`.
/// The run's text is what the agent saw as the answer.
async fn ask_run(
    call: serde_json::Value,
    request: serde_json::Value,
    servers: &[&str],
    opted_in: bool,
    approve: bool,
) -> String {
    let ask = json!({"call": call, "request": request}).to_string();
    let mut s = spec(&[("FAKE_ACP_ASK", &ask)]);
    s.mcp_servers = json!(
        servers
            .iter()
            .map(|n| json!({"name": n, "command": "x", "args": [], "env": []}))
            .collect::<Vec<_>>()
    );
    s.allow_granted_mcp = opted_in;
    s.approve = approve;
    run_once(s).await.unwrap().text
}

fn mcp_call(id: &str, server: &str) -> serde_json::Value {
    json!({"toolCallId": id, "rawInput": {"server": server, "tool": "t", "arguments": {}}})
}

/// An MCP tool approval as codex-acp sends it. `allow_always` comes first, so the pick has to be by kind.
fn mcp_ask(id: &str) -> serde_json::Value {
    json!({
        "_meta": {"is_mcp_tool_approval": true},
        "toolCall": {"toolCallId": id},
        "options": [
            {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
            {"optionId": "once", "name": "Allow", "kind": "allow_once"},
            {"optionId": "cancel", "name": "Cancel", "kind": "reject_once"}
        ]
    })
}

const ALLOWED: &str = r#"asked: {"optionId": "once", "outcome": "selected"}"#;
const REFUSED: &str = r#"asked: {"outcome": "cancelled"}"#;

#[tokio::test]
async fn an_mcp_tool_of_a_granted_server_is_allowed_once_without_approve() {
    let t = ask_run(mcp_call("c1", "h3"), mcp_ask("c1"), &["h3"], true, false).await;
    assert_eq!(t, ALLOWED);
}

#[tokio::test]
async fn every_other_ask_stays_refused_without_approve() {
    // The row is not opted in.
    assert_eq!(
        ask_run(mcp_call("c1", "h3"), mcp_ask("c1"), &["h3"], false, false).await,
        REFUSED
    );
    // No `_meta` flag.
    let mut no_meta = mcp_ask("c1");
    no_meta.as_object_mut().unwrap().remove("_meta");
    assert_eq!(
        ask_run(mcp_call("c1", "h3"), no_meta, &["h3"], true, false).await,
        REFUSED
    );
    // A command ask that carries the flag but whose id names no MCP call.
    assert_eq!(
        ask_run(json!(null), mcp_ask("c1"), &["h3"], true, false).await,
        REFUSED
    );
    // An id the run never saw reported.
    assert_eq!(
        ask_run(mcp_call("c1", "h3"), mcp_ask("zz"), &["h3"], true, false).await,
        REFUSED
    );
    // A reported call with a server but no tool name.
    let no_tool = json!({"toolCallId": "c1", "rawInput": {"server": "h3"}});
    assert_eq!(
        ask_run(no_tool, mcp_ask("c1"), &["h3"], true, false).await,
        REFUSED
    );
    // A server this session did not get.
    assert_eq!(
        ask_run(mcp_call("c1", "other"), mcp_ask("c1"), &["h3"], true, false).await,
        REFUSED
    );
    // No `allow_once` offered: never settle for an "always".
    let mut only_always = mcp_ask("c1");
    only_always["options"] =
        json!([{"optionId": "always", "name": "Always", "kind": "allow_always"}]);
    assert_eq!(
        ask_run(mcp_call("c1", "h3"), only_always, &["h3"], true, false).await,
        REFUSED
    );
}

#[tokio::test]
async fn approve_still_takes_the_first_allow_option() {
    let t = ask_run(
        json!(null),
        json!({"options": [{"optionId": "yes", "kind": "allow_once"}]}),
        &[],
        false,
        true,
    )
    .await;
    assert_eq!(t, r#"asked: {"optionId": "yes", "outcome": "selected"}"#);
}
