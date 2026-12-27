#![allow(clippy::unwrap_used)]
#![cfg(unix)]
//! `kith kernel toolfence` against `kernel/lib/kith_toolfence.py`: the same payload gives the same bytes, and the two hide
//! the same tools. The Python is run for real (python3 on the PATH).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use kith_kernel::toolfence::{ALLOWED, HIDDEN, run};
use serde_json::json;

fn py(args: &[&str], stdin: &[u8]) -> String {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kernel/lib/kith_toolfence.py");
    let mut child = Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn matches_the_python_for_every_payload() {
    let mut payloads: Vec<Vec<u8>> = [
        "",
        "[]",
        "{}",
        "null",
        "nope",
        "{\"tool_name\":\"Read\"",
        "{\"tool_name\":\"\"}",
        "{\"tool_name\":7}",
        "{\"tool_name\":\"Read\",\"tool_name\":\"Artifact\"}",
        "\u{feff}{\"tool_name\":\"Read\"}",
    ]
    .iter()
    .map(|p| p.as_bytes().to_vec())
    .collect();
    payloads.push(b"{\"tool_name\":\"\xff\"}".to_vec());
    let names = ALLOWED.iter().chain(HIDDEN).copied().chain([
        "BrandNewTool",
        "bash",
        "mcp__kithpermit__request_access",
        "mcp__claude_ai_Gmail__search_threads",
        "mcp__kith__invoke",
        "mcp__kith-files__send",
        "mcp__ideas__add",
        "mcp__Claude_Browser__navigate",
        "mcp__claude-in-chrome__navigate",
        "mcp__plugin_jev-browser_jev-browser__browser_open",
        "mcp__computer-use__screenshot",
        "mcp__IDE__executeCode",
        "mcp__ide",
        "mcp__",
        "quote\"\\\n\u{e9}\u{1f600}",
    ]);
    for t in names {
        payloads.push(json!({"tool_name": t}).to_string().into_bytes());
    }
    for t in ["Agent", "Task"] {
        for input in [
            json!(null),
            json!("x"),
            json!([]),
            json!({}),
            json!({"isolation": null}),
            json!({"isolation": "worktree"}),
            json!({"isolation": "remote"}),
            json!({"isolation": ""}),
            json!({"isolation": false}),
            json!({"isolation": ["worktree"]}),
            json!({"isolation": {}}),
        ] {
            payloads.push(
                json!({"tool_name": t, "tool_input": input})
                    .to_string()
                    .into_bytes(),
            );
        }
        payloads.push(json!({"tool_name": t}).to_string().into_bytes());
    }
    for t in ["ListMcpResourcesTool", "ReadMcpResourceTool"] {
        for input in [
            json!(null),
            json!("x"),
            json!([]),
            json!({}),
            json!({"server": null}),
            json!({"server": ""}),
            json!({"server": 1}),
            json!({"server": ["kith"]}),
            json!({"server": "kithpermit"}),
            json!({"server": "kith-files", "uri": "x://y"}),
            json!({"server": "plugin:jev-browser:jev-browser"}),
            json!({"server": "plugin_a_b"}),
            json!({"server": "claude.ai Gmail"}),
            json!({"server": "CLAUDE\n"}),
            json!({"server": "computer-use"}),
            json!({"server": "IDE"}),
            json!({"server": "\u{212a}ith\u{e9}\u{1f600}"}),
        ] {
            payloads.push(
                json!({"tool_name": t, "tool_input": input})
                    .to_string()
                    .into_bytes(),
            );
        }
    }
    for p in payloads {
        assert_eq!(run(&p), py(&[], &p), "{}", String::from_utf8_lossy(&p));
    }
}

#[test]
fn hides_the_same_tools_as_the_python() {
    assert_eq!(py(&["--hidden"], b""), format!("{}\n", HIDDEN.join("\n")));
}
