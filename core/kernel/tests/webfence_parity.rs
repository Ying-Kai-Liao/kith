#![allow(clippy::unwrap_used)]
#![cfg(unix)]
//! `kith kernel toolfence` against `kernel/lib/kith_toolfence.py` for `WebFetch`, over one table (`webfence_cases.json`):
//! the same bytes out of the two hooks and the same names looked up. No real lookup: both get the table's answers. The hook scripts are compared too.

use std::cell::RefCell;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use kith_kernel::toolfence;
use serde_json::{Value, json};

const TABLE: &str = include_str!("webfence_cases.json");

fn lib() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kernel/lib")
}

fn py(args: &[&str], stdin: &[u8]) -> String {
    let mut child = Command::new("python3")
        .arg("-I")
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

const DRIVER: &str = r#"
import json, sys
sys.path.insert(0, sys.argv[1])
import kith_toolfence
out = []
for case in json.loads(sys.stdin.buffer.read()):
    asked = []
    def resolve(host):
        asked.append(host)
        return case.get("dns", ["1.1.1.1"])
    decision = kith_toolfence.check({"tool_name": "WebFetch", "tool_input": {"url": case["url"]}}, resolve)
    out.append([json.dumps(decision) + "\n" if decision else "", asked])
print(json.dumps(out))
"#;

#[test]
fn both_hooks_judge_the_table_alike() {
    let cases: Vec<Value> = serde_json::from_str(TABLE).unwrap();
    let lib = lib();
    let theirs: Vec<Value> = serde_json::from_str(&py(
        &["-c", DRIVER, lib.to_str().unwrap()],
        TABLE.as_bytes(),
    ))
    .unwrap();
    assert_eq!(theirs.len(), cases.len());
    for (case, theirs) in cases.iter().zip(theirs) {
        let asked = RefCell::new(Vec::new());
        let payload = json!({"tool_name": "WebFetch", "tool_input": {"url": case["url"]}});
        let out = toolfence::run_with(payload.to_string().as_bytes(), &|host| {
            asked.borrow_mut().push(host.to_owned());
            let answer = case.get("dns").cloned().unwrap_or(json!(["1.1.1.1"]));
            answer
                .as_array()?
                .iter()
                .map(|a| a.as_str()?.split('%').next()?.parse().ok())
                .collect()
        });
        assert_eq!(json!([out, asked.into_inner()]), theirs, "{}", case["url"]);
        assert_eq!(
            json!(out.is_empty()),
            case["ok"],
            "{}: {}",
            case["why"],
            case["url"]
        );
    }
}

#[test]
fn the_two_hooks_refuse_alike() {
    let script = lib().join("kith_toolfence.py");
    // Addresses that are decided before any lookup.
    for url in [
        json!("http://127.0.0.1/"),
        json!("http://[::1]:8080/"),
        json!("http://192.168.1.1/admin"),
        json!("http://printer.local/"),
        json!("https://user@example.com/"),
        json!(null),
        json!("https://1.1.1.1/"),
    ] {
        let payload = json!({"tool_name": "WebFetch", "tool_input": {"url": url}})
            .to_string()
            .into_bytes();
        let ours = toolfence::run(&payload);
        assert_eq!(ours, py(&[script.to_str().unwrap()], &payload), "{url}");
        assert_eq!(ours.is_empty(), url == json!("https://1.1.1.1/"), "{url}");
    }
    let lone = br#"{"tool_name":"WebFetch","tool_input":{"url":"https://1.1.1.1/\ud800"}}"#;
    assert!(py(&[script.to_str().unwrap()], lone).contains("\"deny\""));
}

#[test]
fn both_call_the_same_names_local() {
    let table = include_str!("local_name_cases.json");
    let lib = lib();
    let theirs: Vec<bool> = serde_json::from_str(&py(
        &[
            "-c",
            "import json, sys\nsys.path.insert(0, sys.argv[1])\nimport kith_webfence\nprint(json.dumps([kith_webfence.local_name(c['host']) for c in json.load(sys.stdin)]))",
            lib.to_str().unwrap(),
        ],
        table.as_bytes(),
    ))
    .unwrap();
    let cases: Vec<Value> = serde_json::from_str(table).unwrap();
    assert_eq!(theirs.len(), cases.len());
    for (case, theirs) in cases.iter().zip(theirs) {
        let host = case["host"].as_str().unwrap();
        assert_eq!(kith_kernel::webfence::local_name(host), theirs, "{host:?}");
    }
}
