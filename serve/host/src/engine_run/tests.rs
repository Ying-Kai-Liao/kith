use super::*;

fn ok(session: &str, text: &str, usage: Option<Usage>) -> Outcome {
    Outcome {
        text: text.to_owned(),
        stop_reason: Some("end_turn".to_owned()),
        usage,
        cost_usd: None,
        session_id: session.to_owned(),
    }
}

#[test]
fn instructions_first_is_what_harness_py_makes() {
    // harness.py: '<hq-agent-instructions>\n%s\n</hq-agent-instructions>\n\nThe instructions above are who you are and
    // how you work for this whole session. The task:\n\n%s'
    assert_eq!(
        instructions_first("You echo.\n", "hi"),
        "<hq-agent-instructions>\nYou echo.\n\n</hq-agent-instructions>\n\nThe instructions above are who you are and how you work for this whole session. The task:\n\nhi"
    );
}

#[test]
fn a_good_run_prints_the_keys_of_finish() {
    let usage = Usage { input: 10, output: 5, cache_read: 2, cache_write: 0 };
    let done = Done::of("opencode", Ok(ok("s1", "answer", Some(usage))), Some(0.25));
    assert_eq!(
        done.json("opencode"),
        json!({"type": "result", "subtype": "success", "harness": "opencode", "is_error": false, "result": "answer",
               "session_id": "opencode:s1", "num_turns": 1, "total_cost_usd": 0.25,
               "usage": {"input": 10, "output": 5, "cache_read": 2}})
    );
}

#[test]
fn zero_cost_and_no_usage_are_null_and_empty() {
    let done = Done::of("codex", Ok(ok("s1", "", None)), Some(0.0));
    let v = done.json("codex");
    assert_eq!(v["total_cost_usd"], Value::Null);
    assert_eq!(v["usage"], json!({}));
    assert_eq!(v["result"], "");
    assert_eq!(v["is_error"], false);
}

#[test]
fn a_failure_keeps_what_it_spent_and_has_no_session() {
    let done = Done::of("opencode", Err(anyhow!("agent process exited: out of memory")), Some(0.25));
    let v = done.json("opencode");
    assert_eq!(v["is_error"], true);
    assert_eq!(v["subtype"], "error");
    assert_eq!(v["result"], "agent process exited: out of memory");
    assert_eq!(v["session_id"], Value::Null);
    assert_eq!(v["total_cost_usd"], 0.25);
    assert!(v.get("usage_limit").is_none());
    // No session, no ledger row (harness.py's record returned for it).
    assert!(done.row("opencode", "opencode", "hi", chrono::Utc::now()).is_none());
}

#[test]
fn a_spent_plan_says_when_it_renews() {
    let mut done = Done::of("codex", Err(anyhow!("x")), None);
    done.usage_limit = Some(UsageLimit { resets_at: Some(1_790_000_000) });
    assert_eq!(done.json("codex")["usage_limit"], json!({"resets_at": 1_790_000_000}));
    done.usage_limit = Some(UsageLimit { resets_at: None });
    assert_eq!(done.json("codex")["usage_limit"], json!({"resets_at": null}));
}

#[test]
fn the_ledger_row_is_harness_py_records() {
    let usage = Usage { input: 10, output: 5, cache_read: 0, cache_write: 3 };
    let done = Done::of("opencode", Ok(ok("s1", "a", Some(usage))), Some(0.5));
    let at = chrono::DateTime::from_timestamp(1_790_000_000, 123_456_000).unwrap();
    let task = format!("  first\n second\t{}", "x".repeat(200));
    let row = done.row("opencode", "fast-1", &task, at).unwrap();
    assert_eq!(row["id"], "opencode:s1@20260921T141320.123456");
    assert_eq!(row["session"], "opencode:s1");
    assert_eq!(row["model"], "opencode/fast-1");
    assert_eq!(row["cost"], 0.5);
    assert_eq!(
        (row["input"].as_u64(), row["output"].as_u64(), row["cache_write"].as_u64()),
        (Some(10), Some(5), Some(3))
    );
    assert!(row.get("cache_read").is_none());
    let turn = row["turn"].as_str().unwrap();
    assert_eq!(turn.chars().count(), 100);
    assert!(turn.starts_with("first second xxx"));
    // No model given: just the engine.
    assert_eq!(done.row("opencode", "opencode", "t", at).unwrap()["model"], "opencode");
}

#[test]
fn only_this_engines_session_resumes() {
    assert_eq!(resume_id("opencode", Some("opencode:abc")).as_deref(), Some("abc"));
    // Ids can hold colons themselves.
    assert_eq!(resume_id("opencode", Some("opencode:a:b")).as_deref(), Some("a:b"));
    assert_eq!(resume_id("opencode", Some("codex:abc")), None);
    assert_eq!(resume_id("opencode", Some("abc")), None);
    assert_eq!(resume_id("opencode", Some("opencode:")), None);
    assert_eq!(resume_id("opencode", None), None);
    assert_eq!(resume_id("opencode", Some("")), None);
}

#[test]
fn mcp_files_merge_and_a_later_one_wins() {
    let dir = std::env::temp_dir().join(format!("kith-engine-run-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.json"), dir.join("b.json"));
    std::fs::write(&a, r#"{"mcpServers": {"x": {"command": "one"}, "y": {"command": "y"}}}"#).unwrap();
    std::fs::write(&b, r#"{"mcpServers": {"x": {"command": "two"}}}"#).unwrap();
    let missing = dir.join("none.json");
    let merged = merge_mcp(&format!("{}\n\n{}\n{}", a.display(), missing.display(), b.display()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(Value::Object(merged), json!({"x": {"command": "two"}, "y": {"command": "y"}}));
}

#[test]
fn the_feed_entry_is_read_into_the_servers_and_gone_before_the_engine_starts() {
    let dir = std::env::temp_dir().join(format!("kith-engine-run-feed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, feed) = (dir.join("1.mcp.json"), dir.join("1.permit.mcp.json"));
    std::fs::write(&a, r#"{"mcpServers": {"steps": {"command": "s"}}}"#).unwrap();
    std::fs::write(&feed, r#"{"mcpServers": {"kithpermit": {"command": "k", "env": {"KITH_ASK_TOKEN": "t"}}}}"#)
        .unwrap();
    let merged = merge_mcp(&format!("{}\n{}", a.display(), feed.display()));
    let (a_left, feed_left) = (a.exists(), feed.exists());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(merged["kithpermit"]["env"]["KITH_ASK_TOKEN"], "t");
    assert_eq!(merged["steps"]["command"], "s", "the step broker's entry stays next to it");
    assert!(a_left, "only the token file is taken");
    assert!(!feed_left, "the token's file is gone once read");
    // the ACP list the engine is handed carries the token as the entry's env, which is how the server gets it
    let list = kith_acp::mcp_servers(&json!({ "mcpServers": merged }));
    let entry = list.as_array().unwrap().iter().find(|e| e["name"] == "kithpermit").unwrap();
    assert_eq!(entry["env"], json!([{"name": "KITH_ASK_TOKEN", "value": "t"}]));
}

#[test]
fn dirs_are_real_paths_once_each() {
    let dir = std::env::temp_dir().join(format!("kith-engine-run-dirs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let real = plain(&std::fs::canonicalize(&dir).unwrap().to_string_lossy());
    let got = real_dirs(&format!("{}\n\n{}\n{}/.", dir.display(), dir.display(), dir.display()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got, vec![real]);
}

#[test]
fn the_engine_does_not_get_the_runs_own_variables() {
    let names = ["KITH_RUN_PROMPT", "KITH_RUN_MCP", "KITH_MODEL", "PATH", "KITH_RUNNER"].map(str::to_owned);
    assert_eq!(run_vars(names.into_iter()), vec!["KITH_RUN_PROMPT", "KITH_RUN_MCP"]);
}

#[tokio::test]
async fn a_hermes_run_without_bypass_exits_cannot_hold() {
    if !engines::HERMES_REFUSES_WITHOUT_BYPASS {
        return;
    }
    let args = Args {
        engine: "hermes".into(),
        json: false,
        resume: None,
        permission_mode: None,
        interactive: false,
        task: vec!["hi".into()],
    };
    assert_eq!(run(args).await.unwrap(), runonce::CANNOT_HOLD);
}

#[tokio::test]
async fn an_agent_stored_on_the_dropped_dsh_engine_gets_a_clear_refusal() {
    let args = Args {
        engine: "dsh".into(),
        json: false,
        resume: None,
        permission_mode: None,
        interactive: false,
        task: vec!["hi".into()],
    };
    assert!(run(args).await.is_err_and(|e| format!("{e:#}").contains("no engine called dsh")));
}

#[test]
fn only_a_network_flag_of_1_gives_the_sandbox_network() {
    assert!(run_network(Some("1")));
    assert!(!run_network(Some("0")));
    assert!(!run_network(Some("true")));
    // KITH_RUN_OWNER=1 alone leaves KITH_RUN_NETWORK unset, which is no network: the old name is gone.
    assert!(!run_network(None));
}

#[test]
fn a_codex_one_shot_with_network_starts_codex_through_the_wrapper_and_asks_for_its_mode_first() {
    let kernel = std::env::temp_dir().join(format!("kith-engine-run-network-{}", std::process::id()));
    std::fs::create_dir_all(kernel.join("lib")).unwrap();
    std::fs::write(kernel.join("lib/codex-network"), "#!/bin/sh\n").unwrap();
    let k = Some(kernel.as_path());
    let workspace = || vec!["workspace-write".to_owned(), "auto".to_owned()];
    let (modes, env) = with_network("codex", false, true, k, workspace(), None);
    assert_eq!(modes, ["permission-profile:kith-network", "workspace-write", "auto"]);
    // The wrapper, and the managed proxy switched on in the session config: plain network is "any Unix socket" to codex.
    assert_eq!(
        env,
        [
            ("CODEX_PATH".to_owned(), kernel.join("lib/codex-network").to_string_lossy().into_owned()),
            ("CODEX_CONFIG".to_owned(), r#"{"features":{"network_proxy":true}}"#.to_owned()),
        ]
    );
    // A CODEX_CONFIG already in the environment keeps its keys; one that is not an object does not stop the proxy.
    let config = |existing| {
        let (_, env) = with_network("codex", false, true, k, workspace(), existing);
        serde_json::from_str::<Value>(&env.iter().find(|(k, _)| k == "CODEX_CONFIG").unwrap().1).unwrap()
    };
    assert_eq!(
        config(Some(r#"{"features":{"x":false},"model":"m"}"#)),
        json!({"features": {"x": false, "network_proxy": true}, "model": "m"})
    );
    assert_eq!(config(Some(r#"{"features":false}"#)), json!({"features": {"network_proxy": true}}));
    assert_eq!(config(Some("[1]")), json!({"features": {"network_proxy": true}}));
    assert_eq!(config(Some("not json")), json!({"features": {"network_proxy": true}}));
    // No network, bypass (full access already has it), another engine, or no wrapper: the modes as they were, no env.
    for (engine, approve, network, k) in
        [("codex", false, false, k), ("codex", true, true, k), ("hermes", false, true, k), ("codex", false, true, None)]
    {
        assert_eq!(
            with_network(engine, approve, network, k, workspace(), Some("{}")),
            (workspace(), Vec::new()),
            "{engine} {approve} {network}"
        );
    }
    let _ = std::fs::remove_dir_all(&kernel);
}

#[test]
fn a_run_that_may_only_continue_refuses_what_it_cannot_resume_and_a_hand_run_starts_a_new_session() {
    // KITH_RESUME_ONLY: a claimed turn on that session (a wake).
    assert_eq!(
        resume_checked("codex", Some("codex:abc"), true),
        Ok(Some("abc".to_owned())),
        "its own session continues"
    );
    assert!(resume_checked("codex", Some("abc"), true).is_err(), "a bare Claude id is not codex's");
    assert!(resume_checked("codex", Some("opencode:abc"), true).is_err());
    assert!(resume_checked("codex", Some("codex:"), true).is_err());
    assert_eq!(resume_checked("codex", None, true), Ok(None), "nothing to continue: a fresh run");
    // A hand run keeps "starting a new one".
    assert_eq!(resume_checked("codex", Some("abc"), false), Ok(None));
}

#[test]
fn a_codex_box_run_goes_through_the_wrapper_with_its_own_profile_and_only_that_mode() {
    let kernel = std::env::temp_dir().join(format!("kith-engine-run-box-{}", std::process::id()));
    std::fs::create_dir_all(kernel.join("lib")).unwrap();
    std::fs::write(kernel.join("lib/codex-network"), "#!/bin/sh\n").unwrap();
    let boxed = CodexBox { read: vec!["/a/role".into()], deny: vec!["/h/.hermes".into()] };
    let writes = vec!["/a".to_owned()];
    let (modes, env) = with_codex_box(&boxed, &writes, false, Some(kernel.as_path()), None).unwrap();
    // No plain workspace-write behind it: an adapter that does not list the mode ends the run before its task.
    assert_eq!(modes, ["permission-profile:kith-box"]);
    let get = |env: &[(String, String)], k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(get(&env, "CODEX_PATH"), Some(kernel.join("lib/codex-network").to_string_lossy().into_owned()));
    assert_eq!(get(&env, "KITH_CODEX_PROFILE_NAME").as_deref(), Some("kith-box"));
    assert_eq!(
        get(&env, "KITH_CODEX_PROFILE").as_deref(),
        Some(
            "{\"extends\" = \":workspace\", \"filesystem\" = {\"/a\" = \"write\", \"/a/role\" = \"read\", \
             \"/h/.hermes\" = \"none\"}}"
        )
    );
    assert_eq!(get(&env, "CODEX_CONFIG"), None, "no proxy without network");
    // uv and HuggingFace folders under the agent's own `files/`, a flag a line, for the wrapper; none of the adapter's own.
    assert_eq!(
        get(&env, "KITH_CODEX_SHELL_ENV").as_deref(),
        Some(
            "shell_environment_policy.set.UV_CACHE_DIR=\"/a/files/.uv/cache\"\n\
             shell_environment_policy.set.UV_TOOL_DIR=\"/a/files/.uv/tools\"\n\
             shell_environment_policy.set.UV_TOOL_BIN_DIR=\"/a/files/.uv/bin\"\n\
             shell_environment_policy.set.UV_PYTHON_INSTALL_DIR=\"/a/files/.uv/python\"\n\
             shell_environment_policy.set.UV_PYTHON_BIN_DIR=\"/a/files/.uv/bin\"\n\
             shell_environment_policy.set.HF_HOME=\"/a/files/.hf\""
        )
    );
    assert!(!env.iter().any(|(k, _)| k.starts_with("UV_") || k == "HF_HOME"));
    // A path with a space, a quote and a newline is still one TOML string on one line.
    let odd = CodexBox { read: vec!["/a b/\"c\nd/role".into()], deny: vec![] };
    let (_, odd) = with_codex_box(&odd, &writes, false, Some(kernel.as_path()), None).unwrap();
    let flags = get(&odd, "KITH_CODEX_SHELL_ENV").unwrap();
    assert_eq!(flags.lines().count(), 6);
    assert_eq!(
        flags.lines().next(),
        Some(r#"shell_environment_policy.set.UV_CACHE_DIR="/a b/\"c\nd/files/.uv/cache""#)
    );
    // With network: the proxy feature in CODEX_CONFIG and the network profile's mode, still the box's folders.
    let (modes, env) = with_codex_box(&boxed, &writes, true, Some(kernel.as_path()), Some(r#"{"model":"m"}"#)).unwrap();
    assert_eq!(modes, ["permission-profile:kith-network"]);
    assert_eq!(get(&env, "CODEX_CONFIG").as_deref(), Some(r#"{"model":"m","features":{"network_proxy":true}}"#));
    assert!(get(&env, "KITH_CODEX_PROFILE").unwrap().contains("\"/a/role\" = \"read\""));
    // A kernel without the wrapper can't hold the run to its folders: no run, never one in a plain mode.
    assert!(with_codex_box(&boxed, &writes, false, None, None).is_err());
    let _ = std::fs::remove_dir_all(&kernel);
}

#[test]
fn a_codex_run_never_has_codexs_built_in_apps_and_keeps_what_the_config_already_held() {
    let get = |env: &[(String, String)]| {
        serde_json::from_str::<Value>(&env.iter().find(|(k, _)| k == "CODEX_CONFIG").unwrap().1).unwrap()
    };
    // The form codex-acp reads: a JSON object of config keys, as for `features.network_proxy` (kernel/tests/kith-codex-box-live
    // passes that one the same way, and the terminal's `--disable apps` is the same key), written exactly so.
    assert_eq!(
        without_apps("codex", Vec::new(), None),
        [("CODEX_CONFIG".to_owned(), r#"{"features":{"apps":false}}"#.to_owned())]
    );
    // Nothing in the environment: the one feature.
    assert_eq!(get(&without_apps("codex", Vec::new(), None)), json!({"features": {"apps": false}}));
    // The process's own config keeps its keys; one that is not an object does not stop the switch.
    assert_eq!(
        get(&without_apps("codex", Vec::new(), Some(r#"{"model":"m","features":{"x":true}}"#))),
        json!({"model": "m", "features": {"x": true, "apps": false}})
    );
    assert_eq!(get(&without_apps("codex", Vec::new(), Some("[1]"))), json!({"features": {"apps": false}}));
    // A network profile's CODEX_CONFIG (already merged with the process's) keeps its proxy feature, and stays the only one.
    let env = vec![
        ("CODEX_PATH".to_owned(), "/w".to_owned()),
        ("CODEX_CONFIG".to_owned(), r#"{"features":{"network_proxy":true}}"#.to_owned()),
    ];
    let env = without_apps("codex", env, Some(r#"{"model":"m"}"#));
    assert_eq!(env.iter().filter(|(k, _)| k == "CODEX_CONFIG").count(), 1);
    assert_eq!(get(&env), json!({"features": {"network_proxy": true, "apps": false}}));
    assert!(env.iter().any(|(k, v)| k == "CODEX_PATH" && v == "/w"));
    // Another engine has no such config.
    assert_eq!(without_apps("hermes", Vec::new(), None).len(), 0);
}
