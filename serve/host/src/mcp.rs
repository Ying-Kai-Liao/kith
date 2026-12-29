//! Built-in stdio MCP servers: `files` shares files and (not in a room with other people) rings the user; `local` and `remote` front a connector.
//! Calls go through authenticated loopback HTTP to the running host: the one [`crate::service::reach`] names. A run
//! from another Kith home has none, so no token is read and nothing is opened, and the reason is what the server says.

use anyhow::Result;
use kith_kernel::hostlocal::which::Use;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

pub const PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Clone, Copy)]
pub enum Server {
    /// `send_only`: the run is for a room with other people, so it gets `send_file` and nothing that reaches the owner.
    Files { send_only: bool },
    /// One Composio app (`composio-<toolkit>`): `search_tools`, `get_tool`, `execute`, all on that app.
    Composio,
}

/// `kith serve mcp composio --connector <id>`: serves the connector's app. The connector id takes the place of the bot
/// name in `serve`; there is no bot, the agent's grant on the connector is what let it start this.
pub async fn serve_composio(connector: String, port: u16) -> Result<()> {
    serve(connector, port, Server::Composio).await
}

/// Serves MCP on stdio until the agent closes it. For `Server::Composio`, `bot` is the connector id.
pub async fn serve(bot: String, port: u16, server: Server) -> Result<()> {
    // With no host of this run the server still starts, so the agent reads why as the tool call's error.
    let host: Arc<Result<Host, &'static str>> =
        Arc::new(crate::service::reach(port, Use::Socket).map(|(data, port)| {
            let token = std::fs::read_to_string(data.join("token")).unwrap_or_default();
            Host { data, port, token: token.trim().to_owned() }
        }));
    let bot: Arc<str> = bot.into();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    // Requests run side by side (a send_file can take minutes); their replies share stdout.
    let (replies, mut outbox) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(msg) = outbox.recv().await {
            let mut line = serde_json::to_vec(&msg)?;
            line.push(b'\n');
            out.write_all(&line).await?;
            out.flush().await?;
        }
        anyhow::Ok(())
    });
    let (name, instructions, available_tools) = match server {
        // An hq agent's chat: its words already reach the user as its reply, so it gets only the way to share files.
        Server::Files { send_only } => {
            let tools = crate::chat::outbox::tools();
            let mut files: Vec<Value> =
                tools.as_array().into_iter().flatten().filter(|t| t["name"] == "send_file").cloned().collect();
            let instructions = if send_only {
                crate::chat::outbox::SEND_ONLY_INSTRUCTIONS
            } else {
                files.push(crate::calls::tool());
                files.push(crate::cards::secret::tool());
                crate::chat::outbox::FILES_INSTRUCTIONS
            };
            ("kith-files", instructions, Value::Array(files))
        }
        Server::Composio => ("kith-composio", crate::market::composio::INSTRUCTIONS, crate::market::composio::tools()),
    };
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = msg.get("id").filter(|id| !id.is_null()).cloned() else {
            continue; // notifications (`notifications/initialized`, cancellations)
        };
        let (replies, host, bot, available_tools) =
            (replies.clone(), host.clone(), bot.clone(), available_tools.clone());
        tokio::spawn(async move {
            let params = &msg["params"];
            let reply = match msg["method"].as_str().unwrap_or_default() {
                "initialize" => Ok(json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": name, "version": env!("CARGO_PKG_VERSION")},
                    "instructions": instructions,
                })),
                "ping" => Ok(json!({})),
                "tools/list" => Ok(json!({"tools": available_tools})),
                "tools/call" if refused(server, params["name"].as_str().unwrap_or_default()).is_some() => {
                    Ok(tool_error(refused(server, params["name"].as_str().unwrap_or_default()).unwrap_or_default()))
                }
                "tools/call" => Ok(match &*host {
                    Ok(host) => call(host, &bot, params, server).await,
                    Err(why) => tool_error(why),
                }),
                method => Err(json!({"code": -32601, "message": format!("unknown method {method}")})),
            };
            let _ = replies.send(match reply {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
            });
        });
    }
    // The agent is gone: replies still pending have no one to read them.
    Ok(())
}

/// Why the files server doesn't pass `tool` on, when it doesn't.
fn refused(server: Server, tool: &str) -> Option<&'static str> {
    let offered = match server {
        Server::Files { send_only: true } => tool == "send_file",
        Server::Files { send_only: false } => ["send_file", "call_person", crate::cards::secret::TOOL].contains(&tool),
        Server::Composio => true,
    };
    (!offered).then_some(match server {
        Server::Files { send_only: true } => "unknown tool: only send_file",
        _ => "unknown tool: only send_file, call_person and request_secret",
    })
}

/// The host a server of this run calls.
struct Host {
    data: PathBuf,
    port: u16,
    token: String,
}

fn tool_error(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": true})
}

/// One tool call through the host. Failures are tool errors the agent can read, not protocol errors.
/// `actor`: the `--bot` this server was started with, the key of the bot's actor that runs it
/// (see `agent::bot::actor_key`), so a call reaches the turn of the place it came from.
async fn call(host: &Host, actor: &str, params: &Value, server: Server) -> Value {
    if matches!(server, Server::Composio) {
        return call_composio(host, actor, params).await;
    }
    let body = json!({
        "botId": crate::agent::bot::bot_of(actor),
        "actor": actor,
        "memoryLane": std::env::var("KITH_SERVE_MEMORY_LANE").ok(),
        "name": params["name"],
        "arguments": params.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({})),
    });
    let (method, timeout) = match server {
        Server::Composio => unreachable!("answered above"),
        Server::Files { .. } => (
            "chatCall",
            Duration::from_secs(if params["name"] == "send_file" {
                crate::chat::outbox::SEND_FILE_TIMEOUT.as_secs() + 10
            } else {
                30
            }),
        ),
    };
    let res = crate::api::local::call(host.data.clone(), host.port, host.token.clone(), method, &body, timeout).await;
    let error = match res {
        Ok((true, v)) => return json!({"content": [{"type": "text", "text": v.to_string()}]}),
        Ok((false, v)) => v["error"].as_str().unwrap_or("the Kith host refused the call").to_owned(),
        Err(e) => e,
    };
    tool_error(&error)
}

/// Who this proxy runs for, sent with every call it makes to the host so the host can check the grant and the person on
/// each one (`market::access`): `agent` (`KITH_AGENT`, set by `kith-auth exec` for the server), `person` (`KITH_PERSON`, in
/// the server's env by `mcp-config`; absent for the owner's runs) and `profile` (`KITH_CONNECTOR_PROFILE`, the account
/// exec resolved, once it sets it). Nothing set is nothing sent: the owner's own terminal run.
fn identity() -> Value {
    let mut who = serde_json::Map::new();
    for (key, var) in [("agent", "KITH_AGENT"), ("person", "KITH_PERSON"), ("profile", "KITH_CONNECTOR_PROFILE")] {
        if let Some(v) = std::env::var(var).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            who.insert(key.to_owned(), v.into());
        }
    }
    Value::Object(who)
}

/// `body` with [`identity`] added.
fn with_identity(mut body: Value) -> Value {
    if let (Some(into), Value::Object(who)) = (body.as_object_mut(), identity()) {
        into.extend(who);
    }
    body
}

/// A tool call of the Composio server, through the host's local-only `composioCall`.
async fn call_composio(host: &Host, connector: &str, params: &Value) -> Value {
    let body = with_identity(json!({
        "connector": connector,
        "name": params["name"],
        "arguments": params.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({})),
    }));
    let res = crate::api::local::call(
        host.data.clone(),
        host.port,
        host.token.clone(),
        "composioCall",
        &body,
        Duration::from_secs(120),
    )
    .await;
    let error = match res {
        Ok((true, v)) => return json!({"content": [{"type": "text", "text": v["result"].to_string()}]}),
        Ok((false, v)) => v["error"].as_str().unwrap_or("the Kith host refused the call").to_owned(),
        Err(e) => e,
    };
    tool_error(&error)
}

/// `kith-serve mcp remote`: a stdio MCP server that forwards every message to a remote
/// connector with the headers and fresh sign-in token the host gives it. Speaks streamable
/// HTTP, and falls back to the older HTTP+SSE transport when the server doesn't.
pub async fn serve_remote(
    connector: String,
    port: u16,
    header_env: &[String],
    header_env_optional: &[String],
) -> Result<()> {
    // Before anything else: a missing variable is the first thing the person must fix.
    // A session that named the old host account reads nothing from its environment, and asks the host per request.
    let headers = if old_session(&connector, env_var) {
        vec![]
    } else {
        let mut headers = env_headers(header_env, env_var)?;
        headers.extend(env_headers_optional(header_env_optional, env_var)?);
        headers
    };
    let (data, port) = crate::service::reach(port, Use::Socket).map_err(|why| anyhow::anyhow!("{connector}: {why}"))?;
    let token = std::fs::read_to_string(data.join("token")).map_err(|_| host_down())?;
    let remote = Remote { data, port, token: token.trim().to_owned(), connector, headers };
    // A kith agent's session starts this with no bot to vouch for it: say why it can't work (host down, connector
    // gone, sign-in missing) on stderr now, instead of answering every request with the same error.
    remote.target(false).await.map_err(|e| anyhow::anyhow!("{}: {e:#}", remote.connector))?;
    // Both transports answer through one writer: the SSE one answers from its own stream.
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(reply) = rx.recv().await {
            let mut line = serde_json::to_vec(&reply)?;
            line.push(b'\n');
            out.write_all(&line).await?;
            out.flush().await?;
        }
        anyhow::Ok(())
    });
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut session: Option<String> = None;
    // The POST endpoint of a server on the older SSE transport, and the task reading its stream.
    let mut legacy: Option<String> = None;
    let mut stream: Option<tokio::task::JoinHandle<()>> = None;
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let replies = match &legacy {
            Some(endpoint) => remote.post_legacy(endpoint, &msg).await,
            None => match remote.forward(&msg, &mut session).await {
                Ok(Some(replies)) => Ok(replies),
                Ok(None) => match remote.open_legacy(tx.clone()).await {
                    Ok((endpoint, reader)) => {
                        let replies = remote.post_legacy(&endpoint, &msg).await;
                        legacy = Some(endpoint);
                        stream = Some(reader);
                        replies
                    }
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            },
        };
        let replies = replies.unwrap_or_else(|e| match msg.get("id").filter(|id| !id.is_null()) {
            // Only requests get an answer; a failed notification is dropped.
            Some(id) => {
                vec![json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": format!("{e:#}")}})]
            }
            None => vec![],
        });
        for reply in replies {
            tx.send(reply)?;
        }
    }
    // The agent is gone: stop reading the stream, then write what's left.
    if let Some(reader) = stream {
        reader.abort();
        let _ = reader.await;
    }
    drop(tx);
    writer.await??;
    Ok(())
}

fn host_down() -> anyhow::Error {
    anyhow::anyhow!("the Kith host isn't running here; start it with `kith serve start`")
}

struct Remote {
    data: PathBuf,
    port: u16,
    token: String,
    connector: String,
    /// Headers read from this process's environment (`--header-env`), sent with every request on top of the host's.
    headers: Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>,
}

/// `--header-env Header=VAR` words as headers with the value of VAR (`get`: the environment). A missing or empty VAR, or
/// a word that isn't `Header=VAR`, is an error naming the variable or the word, never a value.
fn env_headers(
    words: &[String],
    get: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>> {
    env_headers_with(words, get, false)
}

/// `--header-env-optional Header=VAR` words: the same, except that a missing or empty VAR leaves the header out, with no
/// error (an account that never held the key starts without it).
fn env_headers_optional(
    words: &[String],
    get: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>> {
    env_headers_with(words, get, true)
}

fn env_headers_with(
    words: &[String],
    get: impl Fn(&str) -> Option<String>,
    optional: bool,
) -> Result<Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>> {
    let mut out = vec![];
    for word in words {
        let (header, var) = word
            .split_once('=')
            .filter(|(h, v)| !h.is_empty() && !v.is_empty())
            .ok_or_else(|| anyhow::anyhow!("--header-env takes Header=VAR, not `{word}`"))?;
        let found = get(var).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        if optional && found.is_none() {
            continue;
        }
        let value = found.ok_or_else(|| {
            anyhow::anyhow!(
                "the {header} header comes from the environment variable {var}, which isn't set; start this server \
                 through kith-auth (kith <agent> connect <connector>), which fills it from the agent's account"
            )
        })?;
        let name = reqwest::header::HeaderName::from_bytes(header.as_bytes())
            .map_err(|_| anyhow::anyhow!("`{header}` isn't a header name"))?;
        // The error names the variable only: the value is a secret.
        let value = reqwest::header::HeaderValue::from_str(&value)
            .map_err(|_| anyhow::anyhow!("the value of {var} can't be sent as the {header} header"))?;
        out.push((name, value));
    }
    Ok(out)
}

/// The headers of `headerEnvOptional` (header to variable, from the host) that this environment holds. A session that named
/// the old host account reads nothing; a header already read from `--header-env-optional` is not read twice; a variable that
/// is missing is no header and no error. The host is never asked for these: an account without the key starts without it.
fn optional_from_env(
    connector: &str,
    target: &Value,
    have: &[(reqwest::header::HeaderName, reqwest::header::HeaderValue)],
    get: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>> {
    let Some(wanted) = target["headerEnvOptional"].as_object().filter(|_| !old_session(connector, &get)) else {
        return Ok(vec![]);
    };
    let words: Vec<String> = wanted
        .iter()
        .filter(|(h, _)| !have.iter().any(|(k, _)| k.as_str().eq_ignore_ascii_case(h)))
        .filter_map(|(h, var)| Some(format!("{h}={}", var.as_str()?)))
        .collect();
    env_headers_optional(&words, get)
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// A session started before the keys moved names the old host profile (`<connector>/host`); whatever its environment holds
/// is not the account's, so it must not use it and asks the host (which serves the vault only to the migrated account).
/// Shared by the local and the remote proxy; `get` is the environment.
fn old_session(connector: &str, get: impl Fn(&str) -> Option<String>) -> bool {
    get("KITH_CONNECTOR_PROFILE").is_some_and(|p| p == format!("{connector}/host"))
}

/// The headers a migrated connector's host-named variables give from the environment, or None when the host must be
/// asked for the vault's: an old session (never reads the environment) or a variable this environment lacks.
fn env_for_target(
    connector: &str,
    words: &[String],
    get: impl Fn(&str) -> Option<String>,
) -> Option<Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)>> {
    if old_session(connector, &get) {
        return None;
    }
    env_headers(words, get).ok()
}

impl Remote {
    /// One `connectorTarget` call. `vault`: a header variable was missing from the environment, so the host is asked for
    /// the vault's headers, which it gives only to the account the keys were copied to.
    async fn ask(&self, stale: bool, vault: bool) -> Result<Value> {
        let mut body = json!({"id": self.connector, "stale": stale});
        if vault {
            body["vault"] = true.into();
        }
        let (ok, target) = crate::api::local::call(
            self.data.clone(),
            self.port,
            self.token.clone(),
            "connectorTarget",
            &with_identity(body),
            Duration::from_secs(30),
        )
        .await
        .map_err(anyhow::Error::msg)?;
        if !ok {
            anyhow::bail!("{}", target["error"].as_str().unwrap_or("the Kith host refused"));
        }
        Ok(target)
    }

    /// The connector's URL and headers, with a fresh sign-in token (`stale` forces a refresh).
    async fn target(&self, stale: bool) -> Result<(String, reqwest::header::HeaderMap)> {
        let mut target = self.ask(stale, false).await?;
        // A migrated connector's headers are the account's (O5, MUST 4): the host names which header reads which variable,
        // and any `--header-env` already read is kept. A variable this environment lacks (its file was written before the
        // migration) is asked of the host as a whole, which answers only the account the keys were copied to.
        let mut from_env = vec![];
        if let Some(wanted) = target["headerEnv"].as_object() {
            let words: Vec<String> = wanted
                .iter()
                .filter(|(h, _)| !self.headers.iter().any(|(k, _)| k.as_str().eq_ignore_ascii_case(h)))
                .filter_map(|(h, var)| Some(format!("{h}={}", var.as_str()?)))
                .collect();
            match env_for_target(&self.connector, &words, env_var) {
                Some(headers) => from_env = headers,
                None => target = self.ask(stale, true).await?,
            }
        }
        // The headers the account may or may not hold (a key added after the keys moved, O5K) come from the environment
        // when they are there. The vault is never asked for them: an account without one starts without it.
        from_env.extend(optional_from_env(&self.connector, &target, &self.headers, env_var)?);
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in target["headers"].as_object().into_iter().flatten() {
            headers.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes())?,
                reqwest::header::HeaderValue::from_str(v.as_str().unwrap_or_default())?,
            );
        }
        for (k, v) in from_env.iter().chain(&self.headers) {
            headers.insert(k.clone(), v.clone());
        }
        Ok((target["url"].as_str().unwrap_or_default().to_owned(), headers))
    }

    /// Sends one message over streamable HTTP; returns what the server answered (JSON, or
    /// the events of an SSE stream). None: the server doesn't speak streamable HTTP.
    async fn forward(&self, msg: &Value, session: &mut Option<String>) -> Result<Option<Vec<Value>>> {
        for stale in [false, true] {
            let (url, headers) = self.target(stale).await?;
            let mut req = crate::http()
                .post(&url)
                .headers(headers)
                .header("accept", "application/json, text/event-stream")
                .json(msg)
                .timeout(Duration::from_secs(600));
            if let Some(s) = session.as_deref() {
                req = req.header("mcp-session-id", s);
            }
            let res = req.send().await.map_err(|e| anyhow::anyhow!("can't reach {url}: {e}"))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if res.status() == reqwest::StatusCode::NOT_FOUND && session.is_some() && !stale {
                // The server forgot our session; start over without it.
                *session = None;
                continue;
            }
            // The spec's test for an older server: its first POST fails with one of these.
            if session.is_none() && matches!(res.status().as_u16(), 400 | 404 | 405) {
                return Ok(None);
            }
            if let Some(s) = res.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
                *session = Some(s.to_owned());
            }
            if !res.status().is_success() {
                anyhow::bail!("{url} answered {}", res.status());
            }
            if !is_sse(&res) {
                return Ok(Some(json_replies(&res.bytes().await?)?));
            }
            // Read events until the answer to this request arrives (servers may keep the stream open).
            let id = msg.get("id").filter(|id| !id.is_null());
            let mut got = vec![];
            let mut events = Events::new(res);
            while let Some(event) = events.next().await? {
                if let Some(v) = sse_data(&event) {
                    let done = id.is_some_and(|id| v.get("id") == Some(id) && v.get("method").is_none());
                    got.push(v);
                    if done {
                        break;
                    }
                }
            }
            return Ok(Some(got));
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Extensions", self.connector)
    }

    /// Opens the older transport's event stream, which carries every answer from now on
    /// (sent to `tx`); returns the URL messages are posted to and the task reading the stream.
    async fn open_legacy(&self, tx: mpsc::UnboundedSender<Value>) -> Result<(String, tokio::task::JoinHandle<()>)> {
        for stale in [false, true] {
            let (url, headers) = self.target(stale).await?;
            let res = crate::http()
                .get(&url)
                .headers(headers)
                .header("accept", "text/event-stream")
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("can't reach {url}: {e}"))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if !res.status().is_success() || !is_sse(&res) {
                anyhow::bail!("{url} speaks neither streamable HTTP nor SSE ({})", res.status());
            }
            let mut events = Events::new(res);
            let endpoint = loop {
                let event =
                    events.next().await?.ok_or_else(|| anyhow::anyhow!("{url} closed before naming its endpoint"))?;
                if event.lines().any(|l| l.trim() == "event: endpoint" || l.trim() == "event:endpoint") {
                    let path = sse_text(&event);
                    break reqwest::Url::parse(&url)?.join(path.trim())?.to_string();
                }
            };
            let connector = self.connector.clone();
            let reader = tokio::spawn(async move {
                while let Ok(Some(event)) = events.next().await {
                    if let Some(v) = sse_data(&event)
                        && tx.send(v).is_err()
                    {
                        return;
                    }
                }
                // ponytail: the session lives on this stream, so losing it ends the proxy and the
                // agent sees the server exit. Reconnect and re-initialize if that proves too blunt.
                eprintln!("{connector}: the server closed its event stream");
                std::process::exit(1);
            });
            return Ok((endpoint, reader));
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Extensions", self.connector)
    }

    /// Posts one message on the older transport. Answers normally arrive on the stream;
    /// a server that answers in the body is heard too.
    async fn post_legacy(&self, endpoint: &str, msg: &Value) -> Result<Vec<Value>> {
        for stale in [false, true] {
            let (_, headers) = self.target(stale).await?;
            let res = crate::http()
                .post(endpoint)
                .headers(headers)
                .json(msg)
                .timeout(Duration::from_secs(60))
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("can't reach {endpoint}: {e}"))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if !res.status().is_success() {
                anyhow::bail!("{endpoint} answered {}", res.status());
            }
            let body = res.bytes().await?;
            return Ok(json_replies(&body).unwrap_or_default());
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Extensions", self.connector)
    }
}

fn is_sse(res: &reqwest::Response) -> bool {
    res.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/event-stream"))
}

/// A JSON body as messages (one, or a batch); an empty body is none.
fn json_replies(body: &[u8]) -> Result<Vec<Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(vec![]);
    }
    Ok(match serde_json::from_slice::<Value>(body)? {
        Value::Array(all) => all,
        one => vec![one],
    })
}

/// The raw events of an SSE response, one at a time.
struct Events {
    res: reqwest::Response,
    buf: String,
}

impl Events {
    fn new(res: reqwest::Response) -> Self {
        Self { res, buf: String::new() }
    }

    async fn next(&mut self) -> Result<Option<String>> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                return Ok(Some(self.buf.drain(..end + 2).collect()));
            }
            match self.res.chunk().await? {
                Some(chunk) => self.buf.push_str(&String::from_utf8_lossy(&chunk).replace("\r\n", "\n")),
                None => return Ok(None),
            }
        }
    }
}

/// One SSE event's `data:` lines, joined.
fn sse_text(event: &str) -> String {
    event
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .map(|d| d.strip_prefix(' ').unwrap_or(d))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The JSON in one SSE event's `data:` lines.
fn sse_data(event: &str) -> Option<Value> {
    serde_json::from_str(&sse_text(event)).ok()
}

/// One `connectorRuntime` call. `vault`: the environment lacked a name the launch declares, so the host is asked for the
/// vault's values, which it gives only to the account the keys were copied to.
async fn runtime(host: &Host, connector: &str, vault: bool) -> Result<Value> {
    let mut body = json!({"id": connector});
    if vault {
        body["vault"] = true.into();
    }
    let (ok, v) = crate::api::local::call(
        host.data.clone(),
        host.port,
        host.token.clone(),
        "connectorRuntime",
        &with_identity(body),
        Duration::from_secs(60),
    )
    .await
    .map_err(|_| host_down())?;
    if !ok {
        // The host's own sentence says why (a connector that now starts through kith-auth, a grant that is gone).
        let said = v["error"].as_str().filter(|e| !e.is_empty()).map(|e| format!(": {e}")).unwrap_or_default();
        anyhow::bail!("{connector}: connector credentials unavailable; check that it is still installed in Kith{said}");
    }
    Ok(v)
}

/// `${NAME}` in each word is the value of NAME (`get`), `$${` a literal `${`, as `kith-auth exec` reads them. A name that is
/// not one the launch declares, or one with no value, is an error naming the variable, never a value.
pub(crate) fn expand_args(
    args: &[String],
    declared: &[String],
    get: impl Fn(&str) -> Option<String>,
) -> Result<Vec<String>> {
    let mut out = vec![];
    for word in args {
        let mut done = String::new();
        let mut rest = word.as_str();
        while let Some(at) = rest.find("${") {
            if at > 0 && rest.as_bytes()[at - 1] == b'$' {
                // `$${`: a literal `${`.
                done.push_str(&rest[..at - 1]);
                done.push_str("${");
                rest = &rest[at + 2..];
                continue;
            }
            let after = &rest[at + 2..];
            let name = after.split_once('}').map(|(n, _)| n).filter(|n| !n.is_empty());
            let Some(name) = name else {
                done.push_str(&rest[..at + 2]);
                rest = after;
                continue;
            };
            if !declared.iter().any(|d| d == name) {
                anyhow::bail!("an argument uses ${{{name}}}, which is no key of this connector");
            }
            let value = get(name).ok_or_else(|| anyhow::anyhow!("${{{name}}} has no value in this environment"))?;
            done.push_str(&rest[..at]);
            done.push_str(&value);
            rest = &after[name.len() + 1..];
        }
        done.push_str(rest);
        out.push(done);
    }
    Ok(out)
}

/// What an old-form start of a migrated connector runs (O5, MUST 4, environment first): the host's answer names the launch
/// and holds no value, so each declared name is read from this process's environment (`kith-auth exec` filled it from the
/// agent's account) and put into the arguments. Only when one is missing (the session's file was written before the
/// migration) is the host asked for the vault's values. Returns what to spawn, and the values to keep out of an error.
async fn fill_from_environment(host: &Host, connector: &str, v: Value) -> Result<(Value, Vec<String>)> {
    let Some(declared) = v["secrets"].as_array() else { return Ok((v, vec![])) };
    let declared: Vec<String> = declared.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    let get = |name: &str| std::env::var(name).ok().filter(|s| !s.is_empty());
    // A session started before the keys moved names the old host profile; whatever its environment holds is not the
    // account's, so it asks the host (which serves the vault only to the migrated account).
    if old_session(connector, env_var) || !declared.iter().all(|n| get(n).is_some()) {
        return Ok((runtime(host, connector, true).await?, vec![]));
    }
    let args: Vec<String> =
        v["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let mut filled = v.clone();
    filled["args"] = expand_args(&args, &declared, get)?.into();
    Ok((filled, declared.iter().filter_map(|n| get(n)).collect()))
}

/// Inject secrets into the connector process, never the agent's MCP definition.
pub async fn serve_local(connector: String, port: u16) -> Result<()> {
    use std::process::Stdio;
    let (data, port) = crate::service::reach(port, Use::Socket).map_err(|why| anyhow::anyhow!("{connector}: {why}"))?;
    let token = tokio::fs::read_to_string(data.join("token")).await.map_err(|_| host_down())?;
    let host = Host { data, port, token: token.trim().to_owned() };
    let first = runtime(&host, &connector, false).await?;
    let (v, kept) = fill_from_environment(&host, &connector, first).await?;
    let command = v["command"].as_str().ok_or_else(|| anyhow::anyhow!("Not a local connector"))?;
    let secret_args: Option<Vec<usize>> =
        v["secretArgs"].as_array().map(|a| a.iter().filter_map(|i| usize::try_from(i.as_u64()?).ok()).collect());
    let args: Vec<String> =
        v["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    crate::market::runtime::stale_arguments(&args)?;
    let mut child = tokio::process::Command::new(crate::shell::program(command));
    child.args(&args);
    let mut env = kept;
    for (k, v) in v["env"].as_object().into_iter().flatten() {
        if let Some(v) = v.as_str() {
            child.env(k, v);
            env.push(v.to_owned());
        }
    }
    // Nobody read the child's stderr before; keep its last lines for the error below.
    let mut child =
        child.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
    let tail = crate::market::runtime::Tail::default();
    let reader = child.stderr.take().map(|e| tail.collect(e));
    let status = child.wait().await?;
    if let Some(reader) = reader {
        let _ = tokio::time::timeout(Duration::from_secs(2), reader).await;
    }
    if !status.success() {
        let said = tail.text(&crate::market::runtime::secret_values(&env, &args, secret_args.as_deref()));
        if said.is_empty() {
            anyhow::bail!("Connector exited unsuccessfully");
        }
        anyhow::bail!("Connector exited unsuccessfully:\n{said}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Server, refused};

    #[test]
    fn a_send_only_files_server_passes_send_file_alone() {
        let scoped = Server::Files { send_only: true };
        assert_eq!(refused(scoped, "send_file"), None);
        for tool in ["call_person", "request_secret", "other"] {
            assert!(refused(scoped, tool).is_some(), "{tool}");
        }
        assert_eq!(refused(Server::Files { send_only: false }, "call_person"), None);
    }

    use super::*;

    #[test]
    fn reads_sse_events() {
        assert_eq!(sse_data("event: message\ndata: {\"id\":1}\n\n").unwrap()["id"], 1);
        assert_eq!(sse_data("data:{\"a\":\ndata: 2}\n\n").unwrap()["a"], 2);
        assert!(sse_data(": ping\n\n").is_none());
    }

    #[test]
    fn header_env_reads_the_variables_and_names_a_missing_one() {
        let env = |var: &str| match var {
            "HEADER_AUTHORIZATION" => Some("Bearer VALUESECRET".to_owned()),
            "EMPTY" => Some("  ".to_owned()),
            _ => None,
        };
        let words = ["Authorization=HEADER_AUTHORIZATION".to_owned()];
        let got = env_headers(&words, env).unwrap();
        assert_eq!(got[0].0.as_str(), "authorization");
        assert_eq!(got[0].1.to_str().unwrap(), "Bearer VALUESECRET");
        for (word, names) in [("X-Key=NOPE", "NOPE"), ("X-Key=EMPTY", "EMPTY")] {
            let error = format!("{:#}", env_headers(&[word.to_owned()], env).unwrap_err());
            assert!(error.contains(names) && error.contains("X-Key"), "{error}");
            assert!(!error.contains("VALUESECRET"));
        }
        assert!(env_headers(&["nonsense".to_owned()], env).is_err());
        assert_eq!(env_headers(&[], env).unwrap().len(), 0);
    }

    #[test]
    fn an_optional_header_is_left_out_when_its_variable_is_missing() {
        let env = |var: &str| match var {
            "HEADER_X_KEY" => Some("VALUESECRET".to_owned()),
            "EMPTY" => Some("  ".to_owned()),
            _ => None,
        };
        let words = ["X-Key=HEADER_X_KEY".to_owned(), "X-Gone=NOPE".to_owned(), "X-Empty=EMPTY".to_owned()];
        let got = env_headers_optional(&words, env).unwrap();
        assert_eq!(got.len(), 1, "a missing or empty variable is no header and no error");
        assert_eq!((got[0].0.as_str(), got[0].1.to_str().unwrap()), ("x-key", "VALUESECRET"));
        assert!(env_headers(&words, env).is_err(), "the required form still names the missing one");
        assert!(env_headers_optional(&["nonsense".to_owned()], env).is_err(), "a bad word is still refused");
        let bad = |_: &str| Some("a\nb".to_owned());
        let error = format!("{:#}", env_headers_optional(&["X-Key=V".to_owned()], bad).unwrap_err());
        assert!(error.contains('V') && !error.contains("a\nb"), "{error}");
    }

    #[test]
    fn a_proxy_without_the_optional_variable_sends_no_header_and_one_with_it_sends_it() {
        // O5K test (f), the proxy's part: nothing here asks the host's vault, so a missing variable is just no header
        let target = json!({"headerEnvOptional": {"X-Late": "HEADER_X_LATE", "X-Gone": "HEADER_X_GONE"}});
        let env = |profile: Option<&'static str>| {
            move |var: &str| match var {
                "KITH_CONNECTOR_PROFILE" => profile.map(str::to_owned),
                "HEADER_X_LATE" => Some("LATEVALUE".to_owned()),
                _ => None,
            }
        };
        let got = optional_from_env("notion", &target, &[], env(Some("notion/default"))).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0.as_str(), got[0].1.to_str().unwrap()), ("x-late", "LATEVALUE"));
        let bare = |_: &str| None;
        assert_eq!(optional_from_env("notion", &target, &[], bare).unwrap(), vec![]);
        // an old session reads nothing, and a header the command line already gave is not read again
        assert_eq!(optional_from_env("notion", &target, &[], env(Some("notion/host"))).unwrap(), vec![]);
        let given = [(
            reqwest::header::HeaderName::from_static("x-late"),
            reqwest::header::HeaderValue::from_static("FROMARGS"),
        )];
        assert_eq!(optional_from_env("notion", &target, &given, env(None)).unwrap(), vec![]);
        assert_eq!(optional_from_env("notion", &json!({"headerEnv": {}}), &[], env(None)).unwrap(), vec![]);
    }

    #[test]
    fn old_session_ignores_the_environment_for_remote_headers() {
        let env = |var: &str| match var {
            "KITH_CONNECTOR_PROFILE" => Some("notion/host".to_owned()),
            "HEADER_AUTH" => Some("Bearer VALUESECRET".to_owned()),
            _ => None,
        };
        let words = ["Authorization=HEADER_AUTH".to_owned()];
        assert!(old_session("notion", env));
        assert!(!old_session("other", env));
        assert!(env_for_target("notion", &words, env).is_none());
    }

    #[test]
    fn other_profiles_read_the_environment_and_a_missing_variable_asks_the_vault() {
        let words = ["Authorization=HEADER_AUTH".to_owned()];
        let with = |profile: Option<&'static str>| {
            move |var: &str| match var {
                "KITH_CONNECTOR_PROFILE" => profile.map(str::to_owned),
                "HEADER_AUTH" => Some("Bearer V".to_owned()),
                _ => None,
            }
        };
        for profile in [Some("notion/default"), None] {
            let got = env_for_target("notion", &words, with(profile)).unwrap();
            assert_eq!(got[0].1.to_str().unwrap(), "Bearer V");
        }
        let missing = ["Authorization=NOPE".to_owned()];
        assert!(env_for_target("notion", &missing, with(None)).is_none());
    }
}
