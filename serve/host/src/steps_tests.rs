use super::*;
use std::cell::RefCell;

#[derive(Default)]
struct Fake {
    opened: RefCell<Vec<String>>,
    closed: RefCell<Vec<String>>,
}

impl Sink for Fake {
    fn open(&self, row: &Row, _fails: u32) -> Option<String> {
        let id = format!("card-{}-{}", row.agent, row.service);
        self.opened.borrow_mut().push(id.clone());
        Some(id)
    }
    fn close(&self, id: &str) {
        self.closed.borrow_mut().push(id.to_owned());
    }
}

fn row(outcome: &str) -> Row {
    Row { agent: "personal".into(), service: "notion".into(), outcome: outcome.into(), tail: "t".into() }
}

#[test]
fn three_failures_in_a_row_raise_one_item_and_not_two() {
    let (mut t, sink) = (Tracker::default(), Fake::default());
    for _ in 0..2 {
        t.observe(&[row("failed")], &sink);
    }
    assert!(sink.opened.borrow().is_empty());
    for outcome in ["timeout", "failed", "failed"] {
        t.observe(&[row(outcome)], &sink);
    }
    assert_eq!(sink.opened.borrow().len(), 1);
}

#[test]
fn an_ok_row_closes_the_item_and_resets_the_count() {
    let (mut t, sink) = (Tracker::default(), Fake::default());
    for _ in 0..3 {
        t.observe(&[row("failed")], &sink);
    }
    t.observe(&[row("ok")], &sink);
    assert_eq!(*sink.closed.borrow(), ["card-personal-notion"]);
    t.observe(&[row("failed"), row("failed")], &sink);
    assert_eq!(sink.opened.borrow().len(), 1, "two failures after an ok are not three");
    t.observe(&[row("failed")], &sink);
    assert_eq!(sink.opened.borrow().len(), 2);
}

#[test]
fn a_failure_broken_by_ok_is_not_in_a_row_and_busy_rows_change_nothing() {
    let (mut t, sink) = (Tracker::default(), Fake::default());
    for outcome in ["failed", "failed", "busy", "recent", "ok", "failed", "failed"] {
        t.observe(&[row(outcome)], &sink);
    }
    assert!(sink.opened.borrow().is_empty());
}

#[test]
fn an_unreadable_pass_raises_and_closes_nothing() {
    let (mut t, sink) = (Tracker::default(), Fake::default());
    let told = AtomicBool::new(false);
    for _ in 0..3 {
        t.observe(&[row("failed")], &sink);
    }
    for _ in 0..5 {
        settle(&mut t, Pass::Unreadable("exited 2".into()), &sink, &told);
    }
    assert!(sink.closed.borrow().is_empty());
    assert_eq!(sink.opened.borrow().len(), 1);
    // and a failure count is not advanced by it
    let mut fresh = Tracker::default();
    let sink2 = Fake::default();
    fresh.observe(&[row("failed"), row("failed")], &sink2);
    settle(&mut fresh, Pass::Unreadable("x".into()), &sink2, &told);
    fresh.observe(&[row("failed")], &sink2);
    assert_eq!(sink2.opened.borrow().len(), 1);
}

#[test]
fn rows_parse_from_a_list_or_a_steps_object_and_nothing_else_does() {
    let one = r#"[{"agent":"a","service":"s","outcome":"failed","tail":"x","exit":1}]"#;
    assert_eq!(parse(one).unwrap().len(), 1);
    assert_eq!(parse(&format!(r#"{{"steps":{one}}}"#)).unwrap().len(), 1);
    assert_eq!(parse("[]").unwrap(), vec![]);
    assert!(parse("not json").is_none());
    assert!(parse(r#"[{"agent":"a"}]"#).is_none());
}

fn stub(script: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", script]).stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

#[tokio::test]
async fn a_stub_verb_gives_rows_a_refusal_gives_nothing_and_a_hang_is_killed() {
    let rows = r#"echo '[{"agent":"a","service":"s","outcome":"ok","tail":""}]'"#;
    assert!(matches!(run_pass(stub(rows), Duration::from_secs(5)).await, Pass::Rows(r) if r.len() == 1));
    assert!(matches!(run_pass(stub("exit 2"), Duration::from_secs(5)).await, Pass::Unreadable(_)));
    assert!(matches!(run_pass(stub("echo oops"), Duration::from_secs(5)).await, Pass::Unreadable(_)));
    let hung = run_pass(stub("sleep 30"), Duration::from_millis(200)).await;
    assert_eq!(hung, Pass::Unreadable("killed after the time limit".into()));
}

#[test]
fn the_pass_runs_with_no_run_identity_in_its_environment() {
    let cmd = command(PathBuf::from("kith"));
    let std = cmd.as_std();
    let set: Vec<String> = std.get_envs().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    for k in ["KITH_RUN_TOKEN", "CODEX_SANDBOX", "KITH_PERSON", "KITH_TURN_CLAIM"] {
        assert!(!set.iter().any(|s| s == k), "{k} must not reach the verb");
    }
    let args: Vec<_> = std.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(args, ["kernel", "steps", "run", "--all", "--json"]);
}
