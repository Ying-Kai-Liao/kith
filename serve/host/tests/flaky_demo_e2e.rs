// DEMO ONLY (job 20261210-ci-retries-p6): fails its first attempt in a run, passes the retry. Removed before merge.
#[test]
fn a_flaky_e2e_passes_on_its_retry_and_is_listed() {
    let run = std::env::var("NEXTEST_RUN_ID").unwrap_or_else(|_| "local".into());
    let mark = std::env::temp_dir().join(format!("kith-flaky-demo-e2e-{run}"));
    if !mark.exists() {
        std::fs::write(&mark, b"1").unwrap();
        panic!("first attempt fails on purpose");
    }
}
