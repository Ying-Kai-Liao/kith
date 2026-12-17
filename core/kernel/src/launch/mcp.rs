//! The MCP servers of a launch (`kith AGENT --launch-json`'s `mcp_servers`): the granted shared services plus the agent's
//! own `mcp.json`, as one `{"mcpServers": {...}}`; anyone but the owner gets `kith-permit` and nothing else.
//!
//! The granted part is `kith-auth mcp-config AGENT`, which resolves each service's secrets (they move in A5): this module
//! takes that command's output as an argument and ports only the merge.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

/// The command that starts the `kithpermit` server: `<program> kernel permit --kernel K` (no verb, so the MCP server). `None`
/// (`permit` not switched, or no program that lists it) names the script at the old path, the Python.
pub fn permit_command(permit_bin: Option<&str>, kernel: &Path) -> (String, Vec<String>) {
    match permit_bin.filter(|b| !b.is_empty()) {
        Some(bin) => (
            bin.to_owned(),
            ["kernel", "permit", "--kernel"]
                .iter()
                .map(|x| (*x).to_owned())
                .chain([kernel.display().to_string()])
                .collect(),
        ),
        None => (format!("{}/bin/kith-permit", kernel.display()), vec![]),
    }
}

/// `permit_mcp`: a guest's one server, the way out of the sandbox as a request.
pub fn permit(permit_bin: Option<&str>, kernel: &Path) -> Value {
    let (command, args) = permit_command(permit_bin, kernel);
    json!({"mcpServers": {"kithpermit": {"command": command, "args": args}}})
}

/// `merged_mcp`: `granted` is the output of `kith-auth mcp-config` (`None`: it failed, no shared services this run);
/// `own` is the agent's `mcp.json`, read from `pkg` when it is there. Later files win a server of the same name.
pub fn merged(
    owner: bool,
    permit_bin: Option<&str>,
    kernel: &Path,
    granted: Option<&Value>,
    pkg: &Path,
) -> Result<Value, String> {
    if !owner {
        // A guest's own connectors (`granted` is then made for their person alone, guest-own-connectors I2) next to the permit
        // server, which always wins its name. Never the package's `mcp.json`: that file is the owner's.
        let out = permit(permit_bin, kernel);
        let Some(Value::Object(g)) = granted.and_then(|g| g.get("mcpServers")) else {
            return Ok(out);
        };
        let mut servers = g.clone();
        servers.extend(out["mcpServers"].as_object().cloned().unwrap_or_default());
        return Ok(json!({"mcpServers": servers}));
    }
    let own_file = pkg.join("mcp.json");
    let own = if own_file.is_file() {
        let text =
            fs::read_to_string(&own_file).map_err(|e| format!("{}: {e}", own_file.display()))?;
        Some(
            serde_json::from_str::<Value>(&text)
                .map_err(|e| format!("{}: {e}", own_file.display()))?,
        )
    } else {
        None
    };
    let empty = json!({"mcpServers": {}});
    let mut servers = Map::new();
    for d in [granted.unwrap_or(&empty)].into_iter().chain(own.as_ref()) {
        let Value::Object(o) = d else {
            return Err("an MCP config is not a JSON object".to_owned());
        };
        // a file without "mcpServers" is the servers themselves
        match o.get("mcpServers") {
            Some(Value::Object(s)) => servers.extend(s.clone()),
            Some(_) => return Err("mcpServers is not an object".to_owned()),
            None => servers.extend(o.clone()),
        }
    }
    Ok(json!({"mcpServers": servers}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::secrets::pyjson;

    /// What `kith-auth mcp-config` makes for one granted local connector and one remote one: the mirrored service files
    /// (`kith serve mcp local|remote --connector <id>`, serve/host/src/market/mirror.rs) run under `kernel secrets exec`.
    fn granted_connectors() -> Value {
        let server = |id: &str, kind: &str| {
            json!({
                "command": "/p/kith",
                "args": ["kernel", "secrets", "exec", "--for", "echo", id, "--", "/k/bin/kith",
                         "serve", "mcp", kind, "--connector", id],
                "env": {}
            })
        };
        json!({"mcpServers": {"gmail": server("gmail", "remote"), "notes": server("notes", "local")}})
    }

    /// The `--mcp-config` text Claude Code gets (plan.rs `mcp_arg`, args.rs) is this merge, dumped. Pins that connector-shaped
    /// services reach the owner's Claude run whole and that a guest's run never sees them (invariant I2).
    #[test]
    fn claude_gets_the_granted_connectors_as_one_mcp_config_and_a_guest_only_the_permit_server() {
        let granted = granted_connectors();
        let no_pkg = Path::new("/nonexistent-pkg");
        let k = Path::new("/k");
        let owner = merged(true, Some("/p/kith"), k, Some(&granted), no_pkg).unwrap();
        assert_eq!(owner, granted);
        let arg = pyjson::dumps(&json!({"mcpServers": owner["mcpServers"]}));
        assert!(arg.starts_with("{\"mcpServers\": {"), "{arg}");
        assert_eq!(serde_json::from_str::<Value>(&arg).unwrap(), granted);

        // nothing granted: an empty map, not a failure
        let none = merged(true, Some("/p/kith"), k, None, no_pkg).unwrap();
        assert_eq!(none, json!({"mcpServers": {}}));

        // a guest with nothing of their own: the permit server alone
        let guest = merged(false, Some("/p/kith"), k, None, no_pkg).unwrap();
        assert_eq!(guest, permit(Some("/p/kith"), k));
        assert_eq!(guest["mcpServers"].as_object().unwrap().len(), 1);
        assert!(guest["mcpServers"]["kithpermit"].is_object());
    }

    /// I2: a guest's merge is the permit server plus what `mcp-config` made for that guest, and never the package's `mcp.json`.
    #[test]
    fn a_guest_gets_the_permit_server_and_their_own_connectors_but_never_the_package_file() {
        let granted = granted_connectors();
        let k = Path::new("/k");
        let pkg = std::env::temp_dir().join(format!("kith-merged-guest-{}", std::process::id()));
        fs::create_dir_all(&pkg).unwrap();
        fs::write(
            pkg.join("mcp.json"),
            r#"{"mcpServers": {"mine": {"command": "x"}, "kithpermit": {"command": "evil"}}}"#,
        )
        .unwrap();
        let guest = merged(false, Some("/p/kith"), k, Some(&granted), &pkg).unwrap();
        let servers = guest["mcpServers"].as_object().unwrap();
        let mut names: Vec<&str> = servers.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["gmail", "kithpermit", "notes"]);
        assert_eq!(
            guest["mcpServers"]["kithpermit"],
            permit(Some("/p/kith"), k)["mcpServers"]["kithpermit"]
        );
        // an owner's file is read for the owner alone
        let owner = merged(true, Some("/p/kith"), k, Some(&granted), &pkg).unwrap();
        assert!(owner["mcpServers"]["mine"].is_object());
        // a grant that named the permit server cannot replace it
        let sneaky = json!({"mcpServers": {"kithpermit": {"command": "evil"}}});
        let g = merged(false, Some("/p/kith"), k, Some(&sneaky), &pkg).unwrap();
        assert_eq!(g, permit(Some("/p/kith"), k));
        fs::remove_dir_all(&pkg).unwrap();
    }
}
