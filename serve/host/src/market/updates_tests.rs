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

#[test]
fn apply_latest_preserves_credentials() {
    let store = Store::open(std::path::Path::new(":memory:")).expect("store");
    let before = connector("npx", &["-y", "github-mcp@1.0.0"]);
    save_connectors(&store, std::slice::from_ref(&before)).expect("save");
    assert!(apply_latest(&store, &before, &server("npm", "github-mcp", Some("1.1.0"))).expect("update"));
    let after = connectors(&store).expect("read").pop().expect("connector");
    assert_eq!(after.args, ["-y", "github-mcp@1.1.0"]);
    assert_eq!(after.env, before.env);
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
    let items = update_connector_with(&store, None, true, lookup_ok("1.1.0")).await.expect("items");
    let expected =
        UpdateItem { id: "github".into(), from: "1.0.0".into(), to: "1.1.0".into(), applied: false, error: None };
    assert_eq!(items, [expected]);
    assert_eq!(connectors(&store).expect("read")[0].args, ["-y", "github-mcp@1.0.0"]);
}

#[tokio::test]
async fn update_apply_changes_the_row_and_current_ones_are_not_applied() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let items = update_connector_with(&store, Some("github"), false, lookup_ok("1.1.0")).await.expect("items");
    assert!(items[0].applied && items[0].to == "1.1.0");
    assert_eq!(connectors(&store).expect("read")[0].args, ["-y", "github-mcp@1.1.0"]);
    let again = update_connector_with(&store, None, false, lookup_ok("1.1.0")).await.expect("items");
    assert!(!again[0].applied && again[0].from == again[0].to);
}

#[tokio::test]
async fn update_unknown_id_is_not_installed() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let error = update_connector_with(&store, Some("nope"), true, lookup_ok("1.1.0")).await.unwrap_err();
    assert!(format!("{error}").contains("not installed"));
}

#[tokio::test]
async fn update_registry_failure_is_that_items_error() {
    let store = stored(&["-y", "github-mcp@1.0.0"]);
    let items =
        update_connector_with(&store, None, false, async |_: &str| Err(anyhow!("offline"))).await.expect("items");
    assert_eq!(items[0].error.as_deref(), Some("offline"));
    assert!(!items[0].applied);
}
