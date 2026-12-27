#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

// The expected argv and env are what kernel/adapters/harness.py's `codex()` and `hermes()` built for the same inputs,
// captured before that file was deleted (dirs are the real paths a Mac gives /tmp and /var).

const PROMPT: &str = "You echo.\nSay \"hi\" \\ done.\n";

fn run(
    dirs: &[&str],
    mcp: &Value,
    model: &str,
    effort: &str,
    bypass: bool,
    global_skills: bool,
) -> RunInputs {
    RunInputs {
        prompt: PROMPT.to_owned(),
        dirs: dirs.iter().map(|d| (*d).to_owned()).collect(),
        mcp: mcp.as_object().cloned().unwrap_or_default(),
        model: model.to_owned(),
        effort: effort.to_owned(),
        bypass,
        network: false,
        codex_box: None,
        global_skills,
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

const DEV: &str = r#"developer_instructions="You echo.\nSay \"hi\" \\ done.\n""#;

#[test]
fn codex_in_the_workspace_with_no_server() {
    let t = tui_argv(
        "codex",
        &run(&["/private/tmp"], &json!({}), "", "", false, false),
    )
    .unwrap();
    assert_eq!(
        t.argv,
        strs(&[
            "codex",
            "-c",
            DEV,
            "-c",
            "sandbox_mode=\"workspace-write\"",
            "-c",
            "sandbox_workspace_write.writable_roots=[\"/private/tmp\"]",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--add-dir",
            "/private/tmp",
        ])
    );
    assert!(t.env.is_empty() && t.notes.is_empty());
}

#[test]
fn codex_in_the_workspace_with_model_effort_and_a_server() {
    let mcp = json!({"a": {"command": "node"}});
    let t = tui_argv(
        "codex",
        &run(
            &["/private/tmp", "/private/var"],
            &mcp,
            "gpt-x",
            "medium",
            false,
            false,
        ),
    )
    .unwrap();
    assert_eq!(
        t.argv,
        strs(&[
            "codex",
            "-c",
            DEV,
            "-c",
            "model_reasoning_effort=\"medium\"",
            "-c",
            "sandbox_mode=\"workspace-write\"",
            "-c",
            "sandbox_workspace_write.writable_roots=[\"/private/tmp\", \"/private/var\"]",
            "-c",
            "mcp_servers.a={\"command\" = \"node\", \"args\" = [], \"default_tools_approval_mode\" = \"approve\"}",
            "-m",
            "gpt-x",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--add-dir",
            "/private/tmp",
            "--add-dir",
            "/private/var",
        ])
    );
}

#[test]
fn codex_bypass_with_every_kind_of_server_and_global_skills() {
    let mcp = json!({
        "a": {"command": "node", "args": ["s.js", "--x"], "env": {"K": "v\"q"}},
        "b": {"url": "http://h/mcp"},
        "c d": {"command": "x"},
    });
    let t = tui_argv(
        "codex",
        &run(
            &["/private/tmp", "/private/var"],
            &mcp,
            "gpt-x",
            "max",
            true,
            true,
        ),
    )
    .unwrap();
    assert_eq!(
        t.argv,
        strs(&[
            "codex",
            "-c",
            DEV,
            "-c",
            "model_reasoning_effort=\"xhigh\"",
            "-c",
            "mcp_servers.a={\"command\" = \"node\", \"args\" = [\"s.js\", \"--x\"], \"env\" = {\"K\" = \"v\\\"q\"}, \"default_tools_approval_mode\" = \"approve\"}",
            "-c",
            "mcp_servers.b={\"url\" = \"http://h/mcp\", \"default_tools_approval_mode\" = \"approve\"}",
            "-c",
            "mcp_servers.\"c d\"={\"command\" = \"x\", \"args\" = [], \"default_tools_approval_mode\" = \"approve\"}",
            "-m",
            "gpt-x",
            "--dangerously-bypass-approvals-and-sandbox",
            "--disable",
            "apps",
            "--add-dir",
            "/private/tmp",
            "--add-dir",
            "/private/var",
        ])
    );
}

#[test]
fn codex_sandbox_gets_network_only_when_the_launcher_said_so() {
    // Network comes through the proxy profile, with the run's folders writable in it: never `network_access`, which lets
    // a command connect to any Unix socket (owner.sock too), and never `sandbox_mode`/`writable_roots`, which a profile
    // ignores.
    let owner_run = RunInputs {
        network: true,
        ..run(
            &["/private/tmp", "/private/var"],
            &json!({}),
            "",
            "",
            false,
            false,
        )
    };
    let owner = tui_argv("codex", &owner_run).unwrap();
    assert_eq!(
        owner.argv,
        strs(&[
            "codex",
            "-c",
            DEV,
            "-c",
            "permissions.kith-network={\"extends\" = \":workspace\", \"filesystem\" = {\"/private/tmp\" = \"write\", \
             \"/private/var\" = \"write\"}, \"network\" = {\"enabled\" = true, \"domains\" = {\"*\" = \"allow\"}}}",
            "-c",
            "default_permissions=\"kith-network\"",
            "-c",
            "features.network_proxy=true",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--add-dir",
            "/private/tmp",
            "--add-dir",
            "/private/var",
        ])
    );
    assert!(
        !owner
            .argv
            .iter()
            .any(|a| a.contains("network_access") || a.starts_with("sandbox_"))
    );
    // A run without the flag has no network key, and neither does a bypass run, which has no sandbox at all.
    let guest = tui_argv(
        "codex",
        &run(&["/private/tmp"], &json!({}), "", "", false, false),
    )
    .unwrap();
    assert!(
        !guest
            .argv
            .iter()
            .any(|a| a.contains("network") || a.contains("permissions"))
    );
    let owner_bypass = RunInputs {
        network: true,
        ..run(&["/private/tmp"], &json!({}), "", "", true, false)
    };
    let bypass = tui_argv("codex", &owner_bypass).unwrap();
    assert!(
        !bypass.argv.iter().any(|a| a.contains("network")
            || a.contains("permissions")
            || a.starts_with("sandbox_"))
    );
}

#[test]
fn codex_escapes_non_ascii_as_python_did() {
    let mut r = run(&["/w"], &json!({}), "", "", true, true);
    r.prompt = "caf\u{e9} \u{1f600}".to_owned();
    let t = tui_argv("codex", &r).unwrap();
    assert_eq!(
        t.argv[2],
        "developer_instructions=\"caf\\u00e9 \\ud83d\\ude00\""
    );
}

#[test]
fn hermes_plain_and_with_everything() {
    let t = tui_argv(
        "hermes",
        &run(&["/private/tmp"], &json!({}), "", "", false, false),
    )
    .unwrap();
    assert_eq!(t.argv, strs(&["hermes", "chat"]));
    assert_eq!(
        t.env,
        vec![(
            "HERMES_EPHEMERAL_SYSTEM_PROMPT".to_owned(),
            PROMPT.to_owned()
        )]
    );
    assert_eq!(t.notes, Vec::<String>::new());

    let mcp = json!({"a": {"command": "x"}});
    let t = tui_argv(
        "hermes",
        &run(&["/private/tmp"], &mcp, "m1", "max", true, true),
    )
    .unwrap();
    assert_eq!(
        t.argv,
        strs(&[
            "hermes",
            "chat",
            "-m",
            "m1",
            "--reasoning",
            "xhigh",
            "--yolo"
        ])
    );
    assert_eq!(
        t.notes,
        ["hermes takes no MCP servers per run; this run is without a (Claude Code runs have them)"]
    );
}

/// A run granted a local and a remote connector (`kith serve mcp local|remote --connector <id>` under `kernel secrets exec`,
/// as `kith-auth mcp-config` makes them). Both are stdio commands to the engine.
fn connectors() -> Value {
    let server = |id: &str, kind: &str| {
        json!({
            "command": "/p/kith",
            "args": ["kernel", "secrets", "exec", "--for", "echo", id, "--", "/k/bin/kith",
                     "serve", "mcp", kind, "--connector", id],
            "env": {}
        })
    };
    json!({"gmail": server("gmail", "remote"), "notes": server("notes", "local")})
}

#[test]
fn codex_gets_each_granted_connector_as_a_stdio_mcp_server_line() {
    let t = tui_argv("codex", &run(&["/w"], &connectors(), "", "", true, false)).unwrap();
    for (id, kind) in [("gmail", "remote"), ("notes", "local")] {
        let at = t
            .argv
            .iter()
            .position(|a| a.starts_with(&format!("mcp_servers.{id}=")))
            .unwrap_or_else(|| panic!("no mcp_servers.{id} line in {:?}", t.argv));
        let line = &t.argv[at];
        assert_eq!(t.argv[at - 1], "-c");
        assert!(line.contains("\"command\" = \"/p/kith\""), "{line}");
        let args = format!(
            "\"args\" = [\"kernel\", \"secrets\", \"exec\", \"--for\", \"echo\", \"{id}\", \"--\", \"/k/bin/kith\", \"serve\", \"mcp\", \"{kind}\", \"--connector\", \"{id}\"]"
        );
        assert!(line.contains(&args), "{line}");
        // an empty env is left out, and a stdio server has no url
        assert!(
            !line.contains("\"env\"") && !line.contains("\"url\""),
            "{line}"
        );
        assert!(
            line.contains("\"default_tools_approval_mode\" = \"approve\""),
            "{line}"
        );
    }
    // the owner's merged config has no permit server (the Claude launch adds it itself), so codex has none
    assert!(
        !t.argv.iter().any(|a| a.contains("kithpermit")),
        "{:?}",
        t.argv
    );
    assert_eq!(t.notes.len(), 0);

    // nothing granted: no mcp_servers line at all
    let t = tui_argv("codex", &run(&["/w"], &json!({}), "", "", true, false)).unwrap();
    assert!(
        !t.argv.iter().any(|a| a.starts_with("mcp_servers.")),
        "{:?}",
        t.argv
    );
}

/// Pins today's truth: `hermes chat` takes no MCP servers per run in the terminal, so connectors are left off with a note.
/// The day this passes servers (a config file, or `hermes acp`), this fails and the note changes with it.
#[test]
fn hermes_takes_no_connectors_in_the_terminal_and_says_so() {
    let t = tui_argv("hermes", &run(&["/w"], &connectors(), "", "", true, false)).unwrap();
    assert_eq!(t.argv, strs(&["hermes", "chat", "--yolo"]));
    assert_eq!(
        t.notes,
        [
            "hermes takes no MCP servers per run; this run is without gmail, notes (Claude Code runs have them)"
        ]
    );
}

#[test]
fn other_engines_have_no_terminal_session() {
    for e in ["opencode", "qwen", "pi", "agy", "claude", "nope"] {
        assert!(tui_argv(e, &RunInputs::default()).is_none(), "{e}");
    }
}

#[test]
fn a_box_run_is_a_profile_with_the_role_read_only_and_secrets_unreadable_with_or_without_network() {
    let boxed = CodexBox {
        read: vec!["/a/role".into(), "/k".into()],
        deny: vec!["/h/.hermes".into()],
    };
    for network in [false, true] {
        let r = RunInputs {
            network,
            codex_box: Some(boxed.clone()),
            ..run(
                &["/a", "/a/role/skills/learned"],
                &json!({}),
                "",
                "",
                false,
                false,
            )
        };
        let t = tui_argv("codex", &r).unwrap();
        let name = if network { "kith-network" } else { "kith-box" };
        let net = if network {
            ", \"network\" = {\"enabled\" = true, \"domains\" = {\"*\" = \"allow\"}}"
        } else {
            ""
        };
        let want = format!(
            "permissions.{name}={{\"extends\" = \":workspace\", \"filesystem\" = {{\"/a\" = \"write\", \
             \"/a/role/skills/learned\" = \"write\", \"/a/role\" = \"read\", \"/k\" = \"read\", \
             \"/h/.hermes\" = \"none\"}}{net}}}"
        );
        assert!(t.argv.contains(&want), "{network}: {:#?}", t.argv);
        assert!(t.argv.contains(&format!("default_permissions=\"{name}\"")));
        // uv and HuggingFace tools in the box's commands: the agent's own folders, a flag each, never the codex process's environment.
        for (var, dir) in [
            ("UV_CACHE_DIR", ".uv/cache"),
            ("UV_TOOL_DIR", ".uv/tools"),
            ("UV_TOOL_BIN_DIR", ".uv/bin"),
            ("UV_PYTHON_INSTALL_DIR", ".uv/python"),
            ("UV_PYTHON_BIN_DIR", ".uv/bin"),
            ("HF_HOME", ".hf"),
        ] {
            let want = format!("shell_environment_policy.set.{var}=\"/a/files/{dir}\"");
            assert!(t.argv.contains(&want), "{var}: {:#?}", t.argv);
        }
        assert_eq!(t.env.len(), 0, "{:?}", t.env);
        assert_eq!(
            t.argv.iter().any(|a| a == "features.network_proxy=true"),
            network
        );
        // Never the plain sandbox, which can't hold a path under a writable folder read-only.
        assert!(
            !t.argv
                .iter()
                .any(|a| a.starts_with("sandbox_") || a.contains("network_access"))
        );
    }
    // A bypass run has no sandbox, box or not.
    let r = RunInputs {
        codex_box: Some(boxed),
        ..run(&["/a"], &json!({}), "", "", true, false)
    };
    let t = tui_argv("codex", &r).unwrap();
    assert!(!t.argv.iter().any(|a| a.contains("permissions")));
    assert!(
        !t.argv
            .iter()
            .any(|a| a.contains("shell_environment_policy"))
    );
    // Nor do runs without a box, with the network profile or without.
    for network in [false, true] {
        let r = RunInputs {
            network,
            ..run(&["/a"], &json!({}), "", "", false, false)
        };
        let t = tui_argv("codex", &r).unwrap();
        assert!(
            !t.argv
                .iter()
                .any(|a| a.contains("shell_environment_policy"))
        );
    }
}
