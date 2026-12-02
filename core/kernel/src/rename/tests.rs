#![allow(clippy::unwrap_used)]

use std::cell::RefCell;

use super::*;

/// Answers `agents.rename` with `answer`; keeps what it was asked.
struct Fake {
    answer: Result<Value, Fail>,
    asked: RefCell<Vec<(String, Value)>>,
}

impl Fake {
    fn new(answer: Result<Value, Fail>) -> Self {
        Self {
            answer,
            asked: RefCell::new(Vec::new()),
        }
    }
    fn call(&self, method: &str, params: &Value) -> Result<Value, Fail> {
        self.asked
            .borrow_mut()
            .push((method.to_owned(), params.clone()));
        match &self.answer {
            Ok(v) => Ok(v.clone()),
            Err(Fail::Refused(w)) => Err(Fail::Refused(w.clone())),
            Err(Fail::NoAnswer(w)) => Err(Fail::NoAnswer(w.clone())),
        }
    }
}

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn env(name: &str) -> Option<String> {
    match name {
        "HOME" => Some("/home/x".to_owned()),
        "KITH_AGENTS" => Some("/agents".to_owned()),
        _ => None,
    }
}

fn go(fake: &Fake, line: &str) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let c: &Call = &|m, p| fake.call(m, p);
    let code = run(&args(line), &env, c, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn moved() -> Value {
    json!({
        "old": "ask-kai", "new": "whos-kai", "seq": 1, "state": "moving",
        "lines": ["ask-kai is now whos-kai in the core (record 1, moving)", "moved: memberships"],
    })
}

#[test]
fn it_asks_the_core_with_the_callers_view_and_says_what_the_core_said() {
    let fake = Fake::new(Ok(moved()));
    let (code, out, err) = go(&fake, "ask-kai whos-kai --kernel /k");
    assert_eq!((code, err.as_str()), (0, ""));
    let asked = fake.asked.borrow();
    assert_eq!(asked[0].0, "agents.rename");
    assert_eq!(asked[0].1["old"], "ask-kai");
    assert_eq!(asked[0].1["to"], "whos-kai");
    assert_eq!(asked[0].1["kernel"], "/k");
    assert_eq!(asked[0].1["home"], "/home/x");
    assert_eq!(asked[0].1["env"], json!({"KITH_AGENTS": "/agents"}));
    assert!(out.contains("ask-kai is now whos-kai in the core"), "{out}");
    assert!(out.contains("has not moved yet"), "{out}");
    assert!(out.contains("other Macs"), "{out}");
}

#[test]
fn a_done_record_does_not_say_the_folder_is_still_to_move() {
    let mut done = moved();
    done["state"] = json!("done");
    let (code, out, _) = go(&Fake::new(Ok(done)), "ask-kai whos-kai");
    assert_eq!(code, 0);
    assert!(!out.contains("has not moved yet"), "{out}");
    assert!(out.contains("other Macs"), "{out}");
}

#[test]
fn json_prints_the_answer_with_the_each_mac_note() {
    let (code, out, _) = go(&Fake::new(Ok(moved())), "ask-kai whos-kai --json");
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        (v["seq"].clone(), v["state"].clone()),
        (json!(1), json!("moving"))
    );
    assert!(v["eachMac"].as_str().unwrap().contains("other Macs"));
    assert_eq!(v["mentions"], json!([]));
}

#[test]
fn a_refusal_is_one_line_on_stderr_and_exit_1() {
    let fake = Fake::new(Err(Fail::Refused(
        "kith-core: authority: ask-kai has a live claim (claim 3): stop its turn or terminal first"
            .to_owned(),
    )));
    let (code, out, err) = go(&fake, "ask-kai whos-kai");
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err.trim(),
        "kith rename: ask-kai has a live claim (claim 3): stop its turn or terminal first"
    );
}

#[test]
fn a_lost_answer_says_it_is_safe_to_run_again() {
    let fake = Fake::new(Err(Fail::NoAnswer("no core daemon answers".to_owned())));
    let (code, _, err) = go(&fake, "ask-kai whos-kai");
    assert_eq!(code, 1);
    assert!(
        err.contains("safe to repeat") && err.contains("no core daemon answers"),
        "{err}"
    );
}

#[test]
fn usage_errors_ask_nothing() {
    for line in ["", "one", "a b c", "a b --nope", "a b --kernel"] {
        let fake = Fake::new(Ok(moved()));
        let (code, _, err) = go(&fake, line);
        assert_eq!(code, 2, "{line:?}");
        assert!(err.contains("usage: kith rename"), "{line:?}: {err}");
        assert!(fake.asked.borrow().is_empty(), "{line:?}");
    }
}

#[test]
fn help_says_each_mac_needs_its_own_run() {
    let (code, out, _) = go(&Fake::new(Ok(moved())), "--help");
    assert_eq!(code, 0);
    assert!(
        out.contains("usage: kith rename") && out.contains("other Macs"),
        "{out}"
    );
}

#[test]
fn files_that_still_ask_the_old_agent_are_listed_not_edited() {
    let t = std::env::temp_dir().join(format!("kith-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    let skill = t.join("agents/helper/role/skills/x");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "run `kith ask ask-kai \"hi\"`").unwrap();
    std::fs::write(
        t.join("agents/helper/role/agent.md"),
        "kith ask ask-kai-two is another agent",
    )
    .unwrap();
    let env = |n: &str| match n {
        "HOME" => Some(t.display().to_string()),
        "KITH_AGENTS" => Some(t.join("agents").display().to_string()),
        _ => None,
    };
    let hits = mentions_of(&t.join("kernel"), &env, "ask-kai");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(
        hits[0].replace('\\', "/").ends_with("skills/x/SKILL.md"),
        "{hits:?}"
    );
    assert!(says("ask ask-kai", "ask ask-kai") && !says("ask ask-kai.v2", "ask ask-kai"));
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn a_dry_run_asks_for_one_and_says_nothing_was_changed() {
    let fake = Fake::new(Ok(json!({
        "old": "ask-kai", "new": "whos-kai", "seq": 1, "state": "moving",
        "lines": ["ask-kai is now whos-kai in the core (record 1, moving)"],
        "dropped": ["leftover memberships of whos-kai/tommy"],
    })));
    let (code, out, err) = go(&fake, "ask-kai whos-kai --dry-run");
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(fake.asked.borrow()[0].1["dryRun"], json!(true));
    assert!(out.contains("Dry run: nothing was changed"), "{out}");
    assert!(out.contains("Nothing was changed."), "{out}");
    assert!(!out.contains("has not moved yet"), "{out}");
    let (_, json_out, _) = go(&fake, "ask-kai whos-kai --dry-run --json");
    let v: Value = serde_json::from_str(json_out.trim()).unwrap();
    assert_eq!(v["dryRun"], json!(true));
    assert_eq!(v["dropped"][0], "leftover memberships of whos-kai/tommy");
    let _ = go(&fake, "ask-kai whos-kai");
    assert!(
        fake.asked
            .borrow()
            .last()
            .unwrap()
            .1
            .get("dryRun")
            .is_none()
    );
}
