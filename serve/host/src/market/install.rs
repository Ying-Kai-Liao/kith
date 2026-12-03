//! Installing connectors: registry install options and inputs, pasted configs, custom
//! servers, listing and removal.

use super::registry::{listing, registry_server};
use super::template::{Part, fill_all, fill_part, input_for, part};
use super::{Connector, add_connector, catalog, connector_id, connectors, oauth, runtime, update_connectors};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

/// The ways a registry server can run here, each with what the user must fill in.
pub(super) fn install_options(server: &Value) -> Vec<Value> {
    let mut out = vec![];
    for (i, p) in server["packages"].as_array().into_iter().flatten().enumerate() {
        let kind = p["registryType"].as_str().unwrap_or_default();
        if !matches!(kind, "npm" | "pypi" | "oci" | "nuget")
            || p["transport"]["type"].as_str().is_some_and(|t| t != "stdio")
        {
            continue;
        }
        let plan = Plan::of(p);
        let mut inputs: Vec<Value> = vec![];
        for part in &plan.env {
            if part.slots.is_empty() {
                let e = part.item;
                inputs.push(json!({"name": e["name"], "description": e["description"], "secret": e["isSecret"].as_bool().unwrap_or(false),
                                   "required": e["isRequired"].as_bool().unwrap_or(false), "default": e["default"]}));
            }
            inputs.extend(part.slots.iter().map(|s| input_for(part, s)));
        }
        for part in plan.runtime.iter().chain(&plan.package) {
            let a = part.item;
            if part.slots.is_empty()
                && let Some(key) = argument_input(a)
            {
                inputs.push(json!({"name": key, "description": a["description"], "secret": a["isSecret"].as_bool().unwrap_or(false),
                                   "required": a["isRequired"].as_bool().unwrap_or(false), "default": a["default"],
                                   "placeholder": a["valueHint"]}));
            }
            inputs.extend(part.slots.iter().map(|s| input_for(part, s)));
        }
        out.push(json!({"id": format!("package:{i}"), "kind": kind, "label": format!("{kind} · {}", p["identifier"].as_str().unwrap_or_default()), "inputs": inputs}));
    }
    for (i, r) in server["remotes"].as_array().into_iter().flatten().enumerate() {
        if !matches!(r["type"].as_str(), Some("streamable-http" | "sse")) || r["url"].as_str().is_none() {
            continue;
        }
        // `{name}` parts of the URL are the user's to fill in.
        let variables = r["variables"].as_object().into_iter().flatten().map(|(k, v)| {
            json!({"name": k, "description": v["description"], "secret": v["isSecret"].as_bool().unwrap_or(false),
                   "required": v["isRequired"].as_bool().unwrap_or(false), "default": v["default"]})
        });
        let mut taken: HashSet<String> =
            r["variables"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
        let mut headers: Vec<Value> = vec![];
        for h in r["headers"].as_array().into_iter().flatten() {
            let part = part(h, &mut taken);
            if part.slots.is_empty() {
                headers.push(json!({"name": h["name"], "description": h["description"], "secret": h["isSecret"].as_bool().unwrap_or(true),
                                    "required": h["isRequired"].as_bool().unwrap_or(false), "placeholder": h["value"]}));
            }
            headers.extend(part.slots.iter().map(|s| input_for(&part, s)));
        }
        let inputs: Vec<Value> = variables.chain(headers).collect();
        out.push(json!({"id": format!("remote:{i}"), "kind": "remote", "label": "Hosted", "inputs": inputs}));
    }
    // Some servers list a remote per region; one of each kind is enough.
    let mut kinds = HashSet::new();
    out.retain(|o| kinds.insert(o["kind"].as_str().unwrap_or_default().to_owned()));
    out
}

/// The input a registry argument asks the user for: a positional's hint, or a named
/// option's name. None when the registry fixes it (a set value, or a bare flag).
fn argument_input(a: &Value) -> Option<String> {
    if a["value"].is_string() {
        return None;
    }
    let text = |k: &str| a[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    match a["type"].as_str() {
        Some("named") => text("name").filter(|_| a["valueHint"].is_string() || a["default"].is_string()),
        _ => text("valueHint").or_else(|| text("name")).or_else(|| Some("value".into())),
    }
}

/// A package's env vars and arguments, each with the input keys its placeholders take.
/// Install options and install walk the same plan, so a key means the same thing in both.
struct Plan<'a> {
    env: Vec<Part<'a>>,
    runtime: Vec<Part<'a>>,
    package: Vec<Part<'a>>,
}

impl<'a> Plan<'a> {
    fn of(p: &'a Value) -> Self {
        let mut taken = HashSet::new();
        let env = parts(&p["environmentVariables"], &mut taken, |e| e["name"].as_str().map(str::to_owned));
        let runtime = parts(&p["runtimeArguments"], &mut taken, argument_input);
        let package = parts(&p["packageArguments"], &mut taken, argument_input);
        Plan { env, runtime, package }
    }
}

/// The parts of a registry list. An item without placeholders claims its own input key.
fn parts<'a>(list: &'a Value, taken: &mut HashSet<String>, key: impl Fn(&Value) -> Option<String>) -> Vec<Part<'a>> {
    let mut out = vec![];
    for item in list.as_array().into_iter().flatten() {
        let part = part(item, taken);
        if part.slots.is_empty() {
            taken.extend(key(item));
        }
        out.push(part);
    }
    out
}

/// A registry argument list as command-line words, taking values from the user's inputs; each word says whether it
/// carries a secret (the registry's `isSecret` on the argument or on a variable filled into it, or a flag named like a
/// credential), so the install can record it.
fn arguments(list: &[Part], input: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, bool)>> {
    let mut out: Vec<(String, bool)> = vec![];
    for part in list {
        let a = part.item;
        let named = a["type"] == "named";
        let name = a["name"].as_str().unwrap_or_default();
        let value = if part.slots.is_empty() {
            match argument_input(a) {
                None => a["value"].as_str().map(str::to_owned),
                Some(key) => match input(&key).or_else(|| a["default"].as_str().map(str::to_owned)) {
                    Some(v) => Some(v),
                    None if a["isRequired"].as_bool().unwrap_or(false) => bail!("{key} is required"),
                    None => continue,
                },
            }
        } else {
            match fill_part(part, input)? {
                Some(v) => Some(v),
                None => continue,
            }
        };
        if named && !name.is_empty() {
            out.push((name.to_owned(), false));
        }
        let secret = a["isSecret"].as_bool().unwrap_or(false)
            || part.slots.iter().any(|s| s.spec["isSecret"].as_bool().unwrap_or(false))
            || (named && runtime::credential_flag(name));
        out.extend(value.map(|v| (v, secret)));
    }
    Ok(out)
}

/// Puts the user's values into a URL's `{name}` parts, or their defaults.
fn fill_url(url: &str, variables: &Value, input: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    let mut url = url.to_owned();
    for (k, v) in variables.as_object().into_iter().flatten() {
        let value =
            input(k).or_else(|| v["default"].as_str().map(str::to_owned)).ok_or_else(|| anyhow!("{k} is required"))?;
        url = url.replace(&format!("{{{k}}}"), &value);
    }
    if url.contains('{') {
        bail!("this server's URL has parts the registry doesn't describe; add it as a custom connector");
    }
    Ok(url)
}

/// Fills every `{placeholder}` in a header template with the user's value, or uses it as-is.
fn fill(template: Option<&str>, value: &str) -> String {
    let names = template.map(super::template::placeholders).unwrap_or_default();
    match template {
        Some(t) if !names.is_empty() => fill_all(t, &names.iter().map(|n| (n.as_str(), value)).collect::<Vec<_>>()),
        _ => value.to_owned(),
    }
}

/// A bare token in an Authorization header means a bearer token; a value that names its
/// scheme ("Bearer x", "Basic x", "token x") is left alone.
fn with_scheme(header: &str, value: String) -> String {
    if header.eq_ignore_ascii_case("authorization") && !value.is_empty() && !value.contains(char::is_whitespace) {
        format!("Bearer {value}")
    } else {
        value
    }
}

/// The exact package reference passed to the runtime. OCI embeds its version in
/// the identifier; server metadata cannot pin an otherwise floating image.
pub(super) fn package_reference(p: &Value) -> Result<String> {
    let id = p["identifier"].as_str().ok_or_else(|| anyhow!("package has no identifier"))?;
    let unpinned = || anyhow!("{id} has no pinned version in the MCP Registry, so it can't be installed safely");
    let pinned = |v: &str| !v.is_empty() && v != "latest" && !v.contains(['^', '~', '*', ' ']);
    if p["registryType"] == "oci" {
        let valid = if let Some((_, digest)) = id.split_once('@') {
            digest
                .strip_prefix("sha256:")
                .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        } else {
            // A registry port is not an image tag.
            id.rsplit('/').next().and_then(|name| name.rsplit_once(':')).is_some_and(|(_, tag)| {
                pinned(tag)
                    && tag.len() <= 128
                    && tag.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            })
        };
        if !valid {
            return Err(unpinned());
        }
        return Ok(id.to_owned());
    }
    let version = p["version"].as_str().filter(|v| pinned(v)).ok_or_else(unpinned)?;
    Ok(if p["registryType"] == "pypi" { format!("{id}=={version}") } else { format!("{id}@{version}") })
}

/// Command, arguments, env and the positions of the secret arguments.
type PackageCommand = (String, Vec<String>, BTreeMap<String, String>, Vec<usize>);

/// The command, arguments and env that run one registry package with the user's inputs.
fn package_command(p: &Value, input: &dyn Fn(&str) -> Option<String>) -> Result<PackageCommand> {
    let plan = Plan::of(p);
    let reference = package_reference(p)?;
    let mut env = BTreeMap::new();
    for part in &plan.env {
        let e = part.item;
        let Some(k) = e["name"].as_str() else { continue };
        let got = if part.slots.is_empty() {
            match input(k).or_else(|| e["default"].as_str().map(str::to_owned)) {
                None if e["isRequired"].as_bool().unwrap_or(false) => bail!("{k} is required"),
                got => got,
            }
        } else {
            fill_part(part, input)?
        };
        if let Some(v) = got {
            env.insert(k.to_owned(), v);
        }
    }
    let runtime_args = arguments(&plan.runtime, input)?;
    let package_args = arguments(&plan.package, input)?;
    let (command, mut args) = match p["registryType"].as_str() {
        Some("npm") => ("npx", vec!["-y".to_owned()]),
        Some("pypi") => ("uvx", vec![]),
        Some("oci") => {
            let mut args = vec!["run".to_owned(), "-i".into(), "--rm".into()];
            for k in env.keys() {
                args.extend(["-e".into(), k.clone()]);
            }
            ("docker", args)
        }
        Some("nuget") => ("dnx", vec![]),
        _ => bail!("this package type isn't supported"),
    };
    // Runtime arguments come before the package. `-i` and `--rm` are already ours; every
    // other flag (`-e`, `-p`, `-v`) may legitimately repeat.
    let mut marks = vec![];
    for (a, secret) in runtime_args {
        if !(matches!(a.as_str(), "-i" | "--rm") && args.contains(&a)) {
            if secret {
                marks.push(args.len());
            }
            args.push(a);
        }
    }
    args.push(reference);
    if p["registryType"] == "nuget" {
        args.push("--yes".into());
    }
    for (a, secret) in package_args {
        if secret {
            marks.push(args.len());
        }
        args.push(a);
    }
    Ok((command.into(), args, env, marks))
}

/// Installs a registry server with the user's inputs (`{NAME: value}`).
pub async fn install_connector(store: &crate::store::Store, name: &str, option: &str, inputs: &Value) -> Result<Value> {
    let result = install_registry(store, name, option, inputs).await;
    if let Err(e) = &result {
        tracing::warn!(connector = name, stage = "install", "connector install failed: {e}");
    }
    result
}

async fn install_registry(store: &crate::store::Store, name: &str, option: &str, inputs: &Value) -> Result<Value> {
    let server = registry_server(name).await?;
    let input = |k: &str| inputs[k].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
    let (kind, index) = option.split_once(':').ok_or_else(|| anyhow!("unknown install option"))?;
    let index: usize = index.parse().map_err(|_| anyhow!("Unknown install option"))?;
    let all = connectors(store)?;
    if let Some(c) = all.iter().find(|c| c.registry_name.as_deref() == Some(name)) {
        return Ok(c.public());
    }
    let title =
        listing(&server, &all).and_then(|l| l["title"].as_str().map(str::to_owned)).unwrap_or_else(|| name.into());
    let mut c = Connector {
        id: connector_id(store, &title, &all)?,
        name: title,
        description: server["description"].as_str().unwrap_or_default().to_owned(),
        registry_name: Some(name.to_owned()),
        command: None,
        args: vec![],
        env: BTreeMap::new(),
        url: None,
        headers: BTreeMap::new(),
        oauth: None,
        secret_args: None,
        migrated: false,
        migrated_inc: None,
        optional_keys: std::collections::BTreeSet::new(),
        track: crate::market::Track::default(),
    };
    match kind {
        "package" => {
            let p = server["packages"].get(index).ok_or_else(|| anyhow!("Unknown install option"))?;
            let (command, args, env, marks) = package_command(p, &input)?;
            runtime::preflight(&command).await?;
            c.command = Some(command);
            c.args = args;
            c.env = env;
            c.secret_args = Some(marks);
        }
        "remote" => {
            let r = server["remotes"].get(index).ok_or_else(|| anyhow!("Unknown install option"))?;
            c.url = Some(fill_url(r["url"].as_str().unwrap_or_default(), &r["variables"], &input)?);
            let mut taken: HashSet<String> =
                r["variables"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
            for h in r["headers"].as_array().into_iter().flatten() {
                let Some(k) = h["name"].as_str() else { continue };
                let part = part(h, &mut taken);
                let got = if part.slots.is_empty() {
                    match input(k) {
                        None if h["isRequired"].as_bool().unwrap_or(false) => bail!("{k} is required"),
                        got => got.map(|v| fill(h["value"].as_str(), &v)),
                    }
                } else {
                    fill_part(&part, &input)?
                };
                if let Some(v) = got {
                    c.headers.insert(k.to_owned(), with_scheme(k, v));
                }
            }
        }
        _ => bail!("unknown install option"),
    }
    if let Some(url) = &c.url
        && oauth::required(url, &c.headers).await
    {
        c.oauth = Some(oauth::OAuth::default());
    }
    add_connector(store, c)
}

/// A connector you describe yourself: a command line or an https URL.
pub async fn add_custom_connector(store: &crate::store::Store, b: &Value) -> Result<Value> {
    let name =
        b["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("`name` is required"))?;
    let all = connectors(store)?;
    let c = custom(store, name, b, &all).await?;
    add_connector(store, c)
}

/// Adds every server in a pasted MCP config: the `mcpServers` / `servers` JSON that
/// Claude, Cursor, VS Code and most READMEs use, or one server's own entry.
pub async fn import_connectors(store: &crate::store::Store, config: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(config.trim()).context("that isn't JSON")?;
    let servers = config_servers(&v);
    if servers.is_empty() {
        bail!("no MCP servers in that config");
    }
    let all = connectors(store)?;
    let mut pending = vec![];
    for (name, entry) in servers {
        pending.push(custom(store, &name, &entry, &all).await.with_context(|| name.clone())?);
    }
    update_connectors(store, |all| {
        let mut added = vec![];
        for mut c in pending {
            c.id = connector_id(store, &c.name, all)?;
            added.push(c.public());
            all.push(c);
        }
        Ok(json!({"items":added}))
    })
}

/// The named server entries in a pasted config.
fn config_servers(v: &Value) -> Vec<(String, Value)> {
    match ["mcpServers", "servers", "context_servers"].iter().find_map(|k| v[*k].as_object()) {
        Some(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        None if v["command"].is_string() || v["url"].is_string() => {
            vec![(v["name"].as_str().unwrap_or("Custom").to_owned(), v.clone())]
        }
        // `{"github": {"command": …}}`: the map without its wrapper.
        None => v
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, e)| e.is_object())
            .map(|(k, e)| (k.clone(), e.clone()))
            .collect(),
    }
}

/// A connector from `{command, args?, env?}` or `{url, headers?}`. A command without
/// `args` is split like a shell would (quotes work).
async fn custom(store: &crate::store::Store, name: &str, b: &Value, all: &[Connector]) -> Result<Connector> {
    let map = |v: &Value| -> BTreeMap<String, String> {
        v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect()
    };
    let mut c = Connector {
        id: connector_id(store, name, all)?,
        name: name.to_owned(),
        description: b["description"].as_str().unwrap_or_default().to_owned(),
        registry_name: None,
        command: None,
        args: vec![],
        env: map(&b["env"]),
        url: None,
        headers: map(&b["headers"]),
        oauth: None,
        secret_args: None,
        migrated: false,
        migrated_inc: None,
        optional_keys: std::collections::BTreeSet::new(),
        track: crate::market::Track::default(),
    };
    let url =
        ["url", "serverUrl", "httpUrl"].iter().find_map(|k| b[*k].as_str()).map(str::trim).filter(|s| !s.is_empty());
    if let Some(url) = url {
        let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"].iter().any(|p| url.starts_with(p));
        if !url.starts_with("https://") && !local {
            bail!("remote connectors need an https URL");
        }
        if oauth::required(url, &c.headers).await {
            c.oauth = Some(oauth::OAuth::default());
        }
        c.url = Some(url.to_owned());
        return Ok(c);
    }
    let line = b["command"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("give a command or a URL"))?;
    let mut words = match b["args"].as_array() {
        Some(args) => {
            std::iter::once(line.to_owned()).chain(args.iter().filter_map(|a| a.as_str().map(str::to_owned))).collect()
        }
        None => shlex::split(line).ok_or_else(|| anyhow!("the command has an unclosed quote"))?,
    }
    .into_iter();
    c.command = words.next();
    c.args = words.collect();
    // Nobody said which of a custom connector's words are secret: the flag's name is all there is to go on.
    c.secret_args = Some(runtime::credential_marks(&c.args));
    Ok(c)
}

/// Installed MCP servers and the apps connected through Composio, all from the catalog (no vault, so the core can be
/// stopped).
pub fn list_connectors(store: &crate::store::Store) -> Result<Value> {
    let items: Vec<Value> = catalog::entries(store)?.iter().map(catalog::Entry::public).collect();
    Ok(json!({"items": items}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oci_references_do_not_need_a_separate_package_version() {
        for id in [
            "ghcr.io/github/github-mcp-server:2.0.2".to_owned(),
            "localhost:5000/team/server:2.0.2".to_owned(),
            "server:v2.0.2-rc.1".to_owned(),
            format!("ghcr.io/team/server@sha256:{}", "a".repeat(64)),
            format!("ghcr.io/team/server:latest@sha256:{}", "b".repeat(64)),
        ] {
            let mut package = json!({"registryType": "oci", "identifier": id});
            assert_eq!(package_reference(&package).unwrap(), id);
            // Older registry entries also supply a separate package version.
            package["version"] = json!("0.20.0");
            assert_eq!(package_reference(&package).unwrap(), id);
        }
    }

    #[test]
    fn package_metadata_cannot_pin_a_floating_or_invalid_oci_reference() {
        for id in [
            "ghcr.io/github/github-mcp-server",
            "localhost:5000/team/server",
            "server:latest",
            "server:",
            "server:^2.0.2",
            "server:2.*",
            "server:2.0.2 invalid",
            "server:2.0.2\n",
            "server@sha256:",
            "server@sha256:not-a-digest",
            "server:2.0.2@sha256:invalid",
        ] {
            for version in [Value::Null, json!("2.0.2")] {
                let package = json!({"registryType": "oci", "identifier": id, "version": version});
                assert!(package_reference(&package).is_err(), "accepted {package}");
            }
        }
    }

    #[test]
    fn other_registries_still_require_their_own_package_version() {
        for (kind, expected) in [("npm", "server@2.0.2"), ("pypi", "server==2.0.2"), ("nuget", "server@2.0.2")] {
            let mut package = json!({"registryType": kind, "identifier": "server", "version": "2.0.2"});
            assert_eq!(package_reference(&package).unwrap(), expected);
            for version in [Value::Null, json!(""), json!("latest"), json!("^2.0.2"), json!("~2.0.2"), json!("*")] {
                package["version"] = version;
                assert!(package_reference(&package).is_err(), "accepted {package}");
            }
        }
    }

    #[test]
    fn registry_arguments_become_words() {
        let list = json!([
            {"type": "named", "name": "--rm"},
            {"type": "named", "name": "--db", "valueHint": "path", "isRequired": true},
            {"type": "named", "name": "--mode", "value": "ro"},
            {"type": "positional", "valueHint": "source", "isRequired": false},
        ]);
        let input = |k: &str| (k == "--db").then(|| "/tmp/a.db".to_owned());
        let words = |input: &dyn Fn(&str) -> Option<String>| {
            arguments(&parts(&list, &mut HashSet::new(), argument_input), input)
                .map(|all| all.into_iter().map(|(word, _)| word).collect::<Vec<_>>())
        };
        assert_eq!(words(&input).unwrap(), ["--rm", "--db", "/tmp/a.db", "--mode", "ro"]);
        assert!(words(&|_: &str| None).is_err(), "--db is required");
        assert_eq!(argument_input(&list[0]), None);
        assert_eq!(argument_input(&list[3]).as_deref(), Some("source"));
    }

    #[test]
    fn url_templates_fill_in() {
        let vars = json!({"agent_id": {"isRequired": true}, "region": {"default": "us"}});
        let input = |k: &str| (k == "agent_id").then(|| "a1".to_owned());
        assert_eq!(fill_url("https://x/{region}/{agent_id}/mcp", &vars, &input).unwrap(), "https://x/us/a1/mcp");
        assert!(fill_url("https://x/{agent_id}", &vars, &|_: &str| None).is_err());
        assert!(fill_url("https://x/{other}", &json!({}), &|_: &str| None).is_err());
    }

    #[test]
    fn pasted_configs_list_their_servers() {
        let claude = json!({"mcpServers": {"github": {"command": "npx", "args": ["-y", "x"]}, "linear": {"url": "https://l/mcp"}}});
        assert_eq!(config_servers(&claude).len(), 2);
        let vscode = json!({"servers": {"a": {"type": "sse", "url": "https://a/sse"}}});
        assert_eq!(config_servers(&vscode)[0].0, "a");
        let one = json!({"command": "uvx", "args": ["y"]});
        assert_eq!(config_servers(&one)[0].0, "Custom");
        let bare = json!({"fs": {"command": "npx"}});
        assert_eq!(config_servers(&bare)[0].0, "fs");
    }

    #[test]
    fn header_templates_are_filled() {
        assert_eq!(fill(Some("Bearer {api_key}"), "abc"), "Bearer abc");
        assert_eq!(fill(Some("token"), "abc"), "abc");
        assert_eq!(fill(None, "abc"), "abc");
    }

    /// The MCP Registry's io.github.github/github-mcp-server 2.3.0 package, as served.
    fn github() -> Value {
        json!({"registryType": "oci", "identifier": "ghcr.io/github/github-mcp-server:2.3.0", "transport": {"type": "stdio"},
            "runtimeArguments": [
                {"description": "Publish the OAuth callback port", "type": "named", "name": "-p", "value": "127.0.0.1:8085:8085"},
                {"description": "Fixed OAuth callback port", "type": "named", "name": "-e", "value": "GITHUB_OAUTH_CALLBACK_PORT=8085"},
                {"description": "Optional GitHub Personal Access Token. Omit to log in with OAuth on first use.",
                 "variables": {"token": {"format": "string", "isSecret": true}},
                 "type": "named", "name": "-e", "value": "GITHUB_PERSONAL_ACCESS_TOKEN={token}"}]})
    }

    #[test]
    fn github_docker_args_with_and_without_a_token() {
        let none = |_: &str| None;
        let (command, args, env, _) = package_command(&github(), &none).unwrap();
        let base = ["run", "-i", "--rm", "-p", "127.0.0.1:8085:8085", "-e", "GITHUB_OAUTH_CALLBACK_PORT=8085"];
        let image = "ghcr.io/github/github-mcp-server:2.3.0";
        assert_eq!(command, "docker");
        assert_eq!(args, [&base[..], &[image]].concat());
        assert!(env.is_empty());
        let tok = |k: &str| (k == "token").then(|| "ghp_abc".to_owned());
        let (_, args, _, _) = package_command(&github(), &tok).unwrap();
        assert_eq!(args, [&base[..], &["-e", "GITHUB_PERSONAL_ACCESS_TOKEN=ghp_abc", image]].concat());
    }

    #[test]
    fn github_offers_its_token_as_an_optional_secret_input() {
        let server = json!({"packages": [github()]});
        let options = install_options(&server);
        let inputs = options[0]["inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0]["name"], "token");
        assert_eq!(inputs[0]["secret"], true);
        assert_eq!(inputs[0]["required"], false);
        assert!(inputs[0]["description"].as_str().unwrap().contains("Optional"));
    }

    #[test]
    fn a_secret_positional_argument_is_recorded_by_its_position_and_masked() {
        let p = json!({"registryType": "npm", "identifier": "srv", "version": "1.2.3",
            "packageArguments": [
                {"type": "positional", "valueHint": "token", "isSecret": true, "isRequired": true},
                {"type": "named", "name": "--mode", "value": "ro"}]});
        let given = |k: &str| (k == "token").then(|| "POSITIONALSECRET".to_owned());
        let (_, args, _, marks) = package_command(&p, &given).unwrap();
        assert_eq!(args, ["-y", "srv@1.2.3", "POSITIONALSECRET", "--mode", "ro"]);
        assert_eq!(marks, [2]);
        let shown = runtime::redact("failed: POSITIONALSECRET", &runtime::secret_values(&[], &args, Some(&marks)));
        assert_eq!(shown, "failed: ***");
    }

    #[test]
    fn repeated_flags_stay_but_our_own_are_not_doubled() {
        let p = json!({"registryType": "oci", "identifier": "x/y:1.0.0", "runtimeArguments": [
            {"type": "named", "name": "--rm"}, {"type": "named", "name": "-i"},
            {"type": "named", "name": "-v", "value": "a:b"}, {"type": "named", "name": "-v", "value": "c:d"}]});
        let (_, args, _, _) = package_command(&p, &|_: &str| None).unwrap();
        assert_eq!(args, ["run", "-i", "--rm", "-v", "a:b", "-v", "c:d", "x/y:1.0.0"]);
    }

    #[test]
    fn npm_packages_with_plain_args_are_unchanged() {
        let p = json!({"registryType": "npm", "identifier": "srv", "version": "1.2.3",
            "environmentVariables": [{"name": "API_KEY", "isRequired": true, "isSecret": true}],
            "packageArguments": [{"type": "named", "name": "--mode", "value": "ro"}]});
        let key = |k: &str| (k == "API_KEY").then(|| "k".to_owned());
        let (command, args, env, _) = package_command(&p, &key).unwrap();
        assert_eq!((command.as_str(), args), ("npx", ["-y", "srv@1.2.3", "--mode", "ro"].map(String::from).to_vec()));
        assert_eq!(env["API_KEY"], "k");
        let inputs = install_options(&json!({"packages": [p]}))[0]["inputs"].clone();
        assert_eq!(inputs.as_array().unwrap().len(), 1);
    }

    #[test]
    fn colliding_variable_names_get_distinct_inputs() {
        let p = json!({"registryType": "pypi", "identifier": "srv", "version": "1.0.0", "packageArguments": [
            {"type": "named", "name": "--a", "value": "{token}", "variables": {"token": {"isRequired": true}}},
            {"type": "named", "name": "--b", "value": "{token}", "variables": {"token": {"isRequired": true}}}]});
        let names: Vec<_> = install_options(&json!({"packages": [p.clone()]}))[0]["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["token", "token_2"]);
        let input = |k: &str| Some(format!("v-{k}"));
        let (_, args, _, _) = package_command(&p, &input).unwrap();
        assert_eq!(args, ["srv==1.0.0", "--a", "v-token", "--b", "v-token_2"]);
    }

    #[test]
    fn authorization_gets_a_bearer_scheme_only_when_bare() {
        assert_eq!(with_scheme("Authorization", "ghp_x".into()), "Bearer ghp_x");
        assert_eq!(with_scheme("authorization", "ghp_x".into()), "Bearer ghp_x");
        for kept in ["Bearer x", "Basic x", "token x"] {
            assert_eq!(with_scheme("Authorization", kept.into()), kept);
        }
        assert_eq!(with_scheme("X-Api-Key", "k".into()), "k");
    }

    #[test]
    fn header_templates_fill_several_placeholders() {
        assert_eq!(fill(Some("{a}-{b}-{a}"), "z"), "z-z-z");
    }
}
