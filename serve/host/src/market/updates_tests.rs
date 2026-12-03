use super::*;
use crate::market::save_connectors;
use serde_json::json;
use std::collections::BTreeMap;

fn connector(command: &str, args: &[&str]) -> Connector {
    Connector {
        id: "github".into(),
        name: "GitHub".into(),
        description: String::new(),
        registry_name: Some("io.github.github/github-mcp-server".into()),
        command: Some(command.into()),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        env: BTreeMap::from([("TOKEN".into(), "secret".into())]),
        url: None,
        headers: BTreeMap::new(),
        oauth: None,
        secret_args: None,
        migrated: false,
        migrated_inc: None,
        optional_keys: std::collections::BTreeSet::new(),
        track: Track::default(),
    }
}

fn server(kind: &str, identifier: &str, version: Option<&str>) -> Value {
    let mut package = json!({
        "registryType": kind,
        "identifier": identifier,
        "transport": {"type": "stdio"}
    });
    if let Some(version) = version {
        package["version"] = json!(version);
    }
    json!({
        "name": "io.github.github/github-mcp-server",
        "packages": [package]
    })
}

#[test]
fn updates_the_matching_package_argument_and_keeps_other_arguments() {
    let c = connector("npx", &["-y", "@scope/github-mcp@1.2.3", "--mode", "safe"]);
    let change = replacement(&c, &server("npm", "@scope/github-mcp", Some("1.3.0")))
        .expect("matching package")
        .expect("new version");
    assert_eq!(change.index, 1);
    assert_eq!(change.reference, "@scope/github-mcp@1.3.0");
}

#[test]
fn updates_oci_images_when_package_version_is_omitted() {
    let c = connector("docker", &["run", "-i", "--rm", "ghcr.io/github/github-mcp-server:2.0.2"]);
    let change = replacement(&c, &server("oci", "ghcr.io/github/github-mcp-server:2.0.3", None))
        .expect("matching image")
        .expect("new image");
    assert_eq!(change.index, 3);
    assert_eq!(change.reference, "ghcr.io/github/github-mcp-server:2.0.3");
}

#[test]
fn refuses_registry_downgrades() {
    let c = connector("npx", &["-y", "github-mcp@2.0.2"]);
    let result = replacement(&c, &server("npm", "github-mcp", Some("2.0.1")));
    assert!(result.is_err());
}

fn passes<'a>(_: &'a Store, _: &'a Connector) -> Check<'a> {
    Box::pin(async { Ok(Ok(())) })
}

fn fails<'a>(_: &'a Store, _: &'a Connector) -> Check<'a> {
    Box::pin(async { Ok(Err("Connector exited during setup.\nauth failed for ***".into())) })
}

fn cannot_run<'a>(_: &'a Store, _: &'a Connector) -> Check<'a> {
    Box::pin(async { Err(anyhow!("core is down")) })
}

/// Passes, but the owner changed a key while it ran.
fn rotates<'a>(store: &'a Store, _: &'a Connector) -> Check<'a> {
    let done = update_connectors(store, |all| {
        all[0].env.insert("TOKEN".into(), "rotated".into());
        Ok(())
    });
    Box::pin(async move { done.map(|()| Ok(())) })
}

/// Passes, but the owner removed the connector while it ran.
fn removes<'a>(store: &'a Store, _: &'a Connector) -> Check<'a> {
    let done = update_connectors(store, |all| {
        all.clear();
        Ok(())
    });
    Box::pin(async move { done.map(|()| Ok(())) })
}

fn row(store: &Store) -> Connector {
    connectors(store).expect("read").pop().expect("connector")
}

#[tokio::test]
async fn a_passing_candidate_moves_version_and_previous_and_keeps_credentials() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let before = row(&store);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    assert_eq!(apply_latest_with(&store, &before, &new, passes).await.expect("update"), Outcome::Applied);
    let after = row(&store);
    assert_eq!(after.args, ["-y", "github-mcp@1.1.0"]);
    assert_eq!(after.env, before.env);
    assert_eq!(after.track.version.as_deref(), Some("1.1.0"));
    assert_eq!(after.track.previous.as_ref().map(|p| p.version.as_str()), Some("1.0.0"));
    assert!(after.track.updated_at.is_some());
}

#[tokio::test]
async fn a_failing_candidate_never_goes_live_and_is_recorded_once() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let before = row(&store);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    let out = apply_latest_with(&store, &before, &new, fails).await.expect("update");
    assert!(matches!(out, Outcome::Failed(ref why) if why.contains("auth failed for ***")), "{out:?}");
    let after = row(&store);
    assert_eq!(after.args, ["-y", "github-mcp@1.0.0"], "the live row is untouched");
    assert_eq!(after.track.update_failed.as_ref().map(|f| f.version.as_str()), Some("1.1.0"));
    // The same version is never tried again, even by a check that would pass.
    let again = apply_latest_with(&store, &after, &new, passes).await.expect("update");
    assert_eq!(again, Outcome::Held);
    assert_eq!(row(&store).args, ["-y", "github-mcp@1.0.0"]);
    // A newer one is tried.
    let newer = server("npm", "github-mcp", Some("1.2.0"));
    assert_eq!(apply_latest_with(&store, &row(&store), &newer, passes).await.expect("update"), Outcome::Applied);
    assert!(row(&store).track.update_failed.is_none());
}

#[tokio::test]
async fn a_check_that_could_not_run_records_nothing() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    let result = apply_latest_with(&store, &row(&store), &new, cannot_run).await;
    assert!(result.is_err());
    assert!(row(&store).track.is_empty());
}

#[tokio::test]
async fn keys_changed_during_the_check_discard_the_result() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    let out = apply_latest_with(&store, &row(&store), &new, rotates).await.expect("update");
    assert_eq!(out, Outcome::Changed);
    assert_eq!(row(&store).args, ["-y", "github-mcp@1.0.0"]);
}

#[tokio::test]
async fn a_connector_removed_during_the_check_is_not_resurrected() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    let out = apply_latest_with(&store, &row(&store), &new, removes).await.expect("update");
    assert_eq!(out, Outcome::Changed);
    assert_eq!(connectors(&store).expect("read").len(), 0);
}

#[tokio::test]
async fn rollback_restores_the_previous_version_and_holds_the_other_off() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    apply_latest_with(&store, &row(&store), &new, passes).await.expect("update");
    let answer = rollback_connector(&store, "github").expect("rollback");
    assert_eq!(answer["version"], "1.0.0");
    assert_eq!(answer["heldOff"], "1.1.0");
    let after = row(&store);
    assert_eq!(after.args, ["-y", "github-mcp@1.0.0"]);
    assert!(after.track.previous.is_none(), "a second roll back has nothing to go to");
    assert!(rollback_connector(&store, "github").is_err());
    // The held-off version is not tried again; a newer one is.
    assert_eq!(apply_latest_with(&store, &after, &new, passes).await.expect("update"), Outcome::Held);
    let newer = server("npm", "github-mcp", Some("1.2.0"));
    assert_eq!(apply_latest_with(&store, &after, &newer, passes).await.expect("update"), Outcome::Applied);
    assert!(row(&store).track.held_off.is_none());
}

#[tokio::test]
async fn update_apply_reports_a_failed_check_as_the_error() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let c = row(&store);
    let new = server("npm", "github-mcp", Some("1.1.0"));
    let out = apply_latest_with(&store, &c, &new, fails).await.expect("update");
    assert!(matches!(out, Outcome::Failed(_)));
}

#[test]
fn the_catalog_shows_versions_and_failures_but_never_a_value() {
    let mut c = connector("npx", &["-y", "github-mcp@1.0.0"]);
    c.track.previous =
        Some(Previous { version: "0.9.0".into(), command: c.command.clone(), args: vec!["--token=ARGSECRET".into()] });
    c.track.update_failed = Some(Failed { version: "1.1.0".into(), why: "Connector exited during setup.".into() });
    c.track.available = Some("1.2.0".into());
    let entry = super::super::catalog::Entry::from(&c);
    assert_eq!(entry.version.as_deref(), Some("1.0.0"));
    assert_eq!(entry.previous.as_deref(), Some("0.9.0"));
    let shown = serde_json::to_string(&entry).expect("json") + &entry.public().to_string();
    assert!(shown.contains("1.2.0") && shown.contains("updateFailed"));
    assert!(!shown.contains("ARGSECRET") && !shown.contains(":\"secret\""), "{shown}");
}

fn lookup_ok(version: &'static str) -> impl AsyncFn(&str) -> Result<Value> {
    async move |_| Ok(server("npm", "github-mcp", Some(version)))
}

fn stored(args: &[&str]) -> Store {
    let store = Store::open(std::path::Path::new(":memory:")).expect("store");
    save_connectors(&store, &[connector("npx", args)]).expect("save");
    store
}

#[tokio::test]
async fn update_check_lists_the_newer_version_and_writes_nothing() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let items = update_connector_with(&store, None, true, lookup_ok("1.1.0"), passes).await.expect("items");
    let expected =
        UpdateItem { id: "github".into(), from: "1.0.0".into(), to: "1.1.0".into(), applied: false, error: None };
    assert_eq!(items, [expected]);
    assert_eq!(connectors(&store).expect("read")[0].args, ["-y", "github-mcp@1.0.0"]);
}

#[tokio::test]
async fn update_apply_changes_the_row_and_current_ones_are_not_applied() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let items = update_connector_with(&store, Some("github"), false, lookup_ok("1.1.0"), passes).await.expect("items");
    assert!(items[0].applied && items[0].to == "1.1.0");
    assert_eq!(connectors(&store).expect("read")[0].args, ["-y", "github-mcp@1.1.0"]);
    let again = update_connector_with(&store, None, false, lookup_ok("1.1.0"), passes).await.expect("items");
    assert!(!again[0].applied && again[0].from == again[0].to);
}

#[tokio::test]
async fn update_unknown_id_is_not_installed() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let error = update_connector_with(&store, Some("nope"), true, lookup_ok("1.1.0"), passes).await.unwrap_err();
    assert!(format!("{error}").contains("not installed"));
}

#[tokio::test]
async fn update_registry_failure_is_that_items_error() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let items = update_connector_with(&store, None, false, async |_: &str| Err(anyhow!("offline")), passes)
        .await
        .expect("items");
    assert_eq!(items[0].error.as_deref(), Some("offline"));
    assert!(!items[0].applied);
}
