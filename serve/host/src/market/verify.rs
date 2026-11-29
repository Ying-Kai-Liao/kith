//! Check the MCP handshake and tool discovery before reporting a connector ready.
use super::runtime::{Tail, redact};
use crate::store::Store;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

pub async fn verify(store: &Store, id: &str, port: u16) -> Result<Value> {
    if let Some(toolkit) = id.strip_prefix(super::composio::PREFIX) {
        let connections = super::composio::refresh(store).await?;
        if connections.iter().any(|c| c.toolkit == toolkit && c.active()) {
            return Ok(json!({"status":"ready"}));
        }
        bail!("Finish signing in before checking this connection.");
    }
    let c = super::connectors(store)?.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!("Unknown connector"))?;
    if c.oauth.as_ref().is_some_and(|o| !o.signed_in()) {
        bail!("Sign in before checking this connection.");
    }
    let mut secrets: Vec<String> = c.headers.values().cloned().collect();
    let mut command = if let Some(exe) = &c.command {
        super::runtime::stale_arguments(&c.args)?;
        super::runtime::preflight(exe).await?;
        let mut command = Command::new(crate::shell::program(exe));
        command.args(&c.args);
        let mut env = vec![];
        for (name, value) in &c.env {
            let value = super::passwords::resolve(store, value).await?;
            env.push(value.clone());
            command.env(name, value);
        }
        secrets.extend(super::runtime::secret_values(&env, &c.args));
        command
    } else {
        let mut command = Command::new(std::env::current_exe()?);
        command.args(["mcp", "remote", "--connector", id, "--port", &port.to_string()]);
        command
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| {
            anyhow!("Could not start the connector. Check that its runtime works on this computer and retry.")
        })?;
    let tail = Tail::default();
    let stderr = child.stderr.take().map(|e| tail.collect(e));
    let mut input = child.stdin.take().ok_or_else(|| anyhow!("Connector input unavailable"))?;
    let output = child.stdout.take().ok_or_else(|| anyhow!("Connector output unavailable"))?;
    let mut lines = BufReader::new(output).lines();
    let check = async {
        for (id, method, params) in [
            (
                1,
                "initialize",
                json!({"protocolVersion":crate::mcp::PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":"Kith","version":env!("CARGO_PKG_VERSION")}}),
            ),
            (2, "tools/list", json!({})),
        ] {
            let wire = format!("{}\n", json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
            input.write_all(wire.as_bytes()).await?;
            input.flush().await?;
            loop {
                let line = lines.next_line().await?.ok_or(Exited)?;
                if line.len() > 4 * 1024 * 1024 {
                    bail!("Connector response too large");
                }
                let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if reply["id"] != id {
                    continue;
                }
                if reply.get("error").is_some() {
                    let said = reply["error"]["message"].as_str().unwrap_or_default();
                    let said = redact(&said.chars().take(300).collect::<String>(), &secrets);
                    bail!("Connector rejected setup: {said}. Check its credentials and try again.");
                }
                if id == 1 {
                    if !reply["result"]["protocolVersion"].is_string() {
                        bail!("Invalid MCP handshake");
                    }
                    input.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await?;
                } else {
                    let tools = reply["result"]["tools"]
                        .as_array()
                        .ok_or_else(|| anyhow!("Connector did not return its tools"))?;
                    return Ok(json!({"status":"ready","toolCount":tools.len()}));
                }
                break;
            }
        }
        bail!("Connector verification did not complete")
    };
    // A first start can pull a Docker image, which takes far longer than a warm start.
    let limit = if c.command.as_deref().is_some_and(|e| e.ends_with("docker")) { 300 } else { 90 };
    let result = tokio::time::timeout(Duration::from_secs(limit), check).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    // The pipe closes with the child; give the reader a moment to finish.
    if let Some(reader) = stderr {
        let _ = tokio::time::timeout(Duration::from_secs(2), reader).await;
    }
    let said = tail.text(&secrets);
    let with_tail = |msg: &str| if said.is_empty() { msg.to_owned() } else { format!("{msg}\n{said}") };
    match result {
        Err(_) => bail!(with_tail(
            "Connector setup timed out. The first start can take a few minutes while its image downloads; check the runtime and connection, then retry."
        )),
        Ok(Err(e)) if e.is::<Exited>() => bail!(with_tail("Connector exited during setup.")),
        Ok(r) => r,
    }
}

/// The connector's output closed before it answered.
#[derive(Debug)]
struct Exited;

impl std::fmt::Display for Exited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connector exited during setup")
    }
}

impl std::error::Error for Exited {}
