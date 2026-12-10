// DEMO ONLY (job 20261210-ci-retries-p6): fails its first attempt in a run; a unit test gets no retry, so the job is red.
#[test]
fn a_flaky_unit_test_is_not_retried() {
    let run = std::env::var("NEXTEST_RUN_ID").unwrap_or_else(|_| "local".into());
    let mark = std::env::temp_dir().join(format!("kith-flaky-demo-unit-{run}"));
    if !mark.exists() {
        std::fs::write(&mark, b"1").unwrap();
        panic!("first attempt fails on purpose");
    }
}
