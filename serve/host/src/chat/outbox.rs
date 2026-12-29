//! The kith-files MCP server's `send_file`: how an agent shares files with the user in its chat, a thread or a group room.

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

macro_rules! send_file_instructions {
    () => {
        "Use send_file(path, name?) to give the user an image or any other regular file (up to 100 MiB) in this chat, thread or room: \
images show inline, other files as a download card. To share several images or files at once, pass them together in one call with send_file(paths) (up to 10): they show as one group. A local path in your reply is not a download. \
In a group room, everyone who sees the message can open the file. A successful call is final; don't repeat it."
    };
}

/// An hq agent's: what it writes already reaches the user as its reply, so only files need a tool.
pub const FILES_INSTRUCTIONS: &str = concat!(
    send_file_instructions!(),
    " On a call, send_file works too: the user sees the file in the chat, nothing is read aloud. \
Use call_person(reason) only for something that truly needs the user's voice now: it rings their open Kith app, and the answer says ringing, busy, rate-limited or not-allowed. Don't call again to chase it. \
Use request_secret(service, purpose) when you need a service's key: the user gets a private card, you never see the key, and you are told its name once it is saved. Ask once, then end your turn."
);

/// The server of a turn in a room with other people: it has `send_file` alone.
pub const SEND_ONLY_INSTRUCTIONS: &str = send_file_instructions!();

/// How long a `send_file` call may take: up to ten copies. The kith-files server's chatCall timeout for it (mcp.rs) must stay above.
pub const SEND_FILE_TIMEOUT: Duration = Duration::from_secs(120);

pub fn tools() -> Value {
    json!([{
        "name": "send_file",
        "description": "Share regular files with the user in this chat, thread or group room. Any file type, including empty files, up to 100 MiB each. The host saves an immutable copy. Paths are absolute or relative to your working directory. Give one file as path, or several as paths (up to 10) in one call: they show as one group, and if any fails nothing is sent. A successful response means the file message was published; do not repeat it.",
        "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "paths": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 10, "description": "Several files to share together, instead of path."}, "name": {"type": "string", "description": "Optional display filename, without folders. Only with path."}}},
        "annotations": {"readOnlyHint": false, "idempotentHint": false},
    }])
}

/// `actor`: the bot's actor whose agent called (see `agent::bot::actor_key`); the message goes to its turn.
pub async fn call(hub: &Arc<Hub>, actor: &str, name: &str, args: &Value) -> Result<Value> {
    if name == "send_file" {
        return send_file(hub, actor, args).await;
    }
    bail!("unknown chat tool: {name}")
}

struct CancelCopy(Arc<std::sync::atomic::AtomicBool>);
impl Drop for CancelCopy {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// The files a `send_file` call names, and the optional display name: exactly one of `path` / `paths`.
fn parse_files(args: &Value) -> Result<(Vec<String>, Option<String>)> {
    let name = match args.get("name") {
        Some(value) => Some(crate::chat::files::name(value.as_str().ok_or_else(|| anyhow!("name must be a string"))?)?),
        None => None,
    };
    let one = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    match (args.get("path"), args.get("paths")) {
        (Some(path), None) => Ok((vec![one(path).ok_or_else(|| anyhow!("path must be a nonempty string"))?], name)),
        (None, Some(paths)) => {
            ensure!(name.is_none(), "name only works with path, not paths");
            let paths = paths.as_array().ok_or_else(|| anyhow!("paths must be an array of strings"))?;
            let max = crate::chat::files::MAX_BATCH;
            ensure!((1..=max).contains(&paths.len()), "paths must hold 1 to {max} files");
            let paths = paths
                .iter()
                .map(|p| one(p).ok_or_else(|| anyhow!("every path must be a nonempty string")))
                .collect::<Result<_>>()?;
            Ok((paths, None))
        }
        (None, None) => bail!("path or paths is required"),
        (Some(_), Some(_)) => bail!("give path or paths, not both"),
    }
}

async fn send_file(hub: &Arc<Hub>, actor: &str, args: &Value) -> Result<Value> {
    let (paths, name) = parse_files(args)?;
    let guard = CancelCopy(Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let (reply, delivered) = tokio::sync::oneshot::channel();
    hub.send_to_actor(actor, Cmd::SendFile { paths, name, cancelled: guard.0.clone(), reply })?;
    let result = tokio::time::timeout(SEND_FILE_TIMEOUT, delivered).await;
    let delivered = result.map_err(|_| anyhow!("file sharing timed out; check the conversation before retrying"))?;
    delivered.map_err(|_| anyhow!("file sharing interrupted"))??;
    Ok(json!({"sent": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn single_path_and_name_work_as_before() {
        let (paths, name) = parse_files(&json!({"path": "a.png", "name": "x.png"})).unwrap();
        assert_eq!((paths, name), (strs(&["a.png"]), Some("x.png".to_owned())));
    }

    #[test]
    fn paths_keep_their_order_and_duplicates() {
        let (paths, name) = parse_files(&json!({"paths": ["b", "a", "b"]})).unwrap();
        assert_eq!((paths, name), (strs(&["b", "a", "b"]), None));
    }

    #[test]
    fn rejects_bad_shapes() {
        let eleven: Vec<String> = (0..11).map(|i| i.to_string()).collect();
        for args in [
            json!({}),
            json!({"path": "a", "paths": ["b"]}),
            json!({"paths": ["a"], "name": "x"}),
            json!({"paths": []}),
            json!({"paths": eleven}),
            json!({"paths": ["a", ""]}),
            json!({"paths": "a"}),
            json!({"path": ""}),
        ] {
            assert!(parse_files(&args).is_err(), "{args}");
        }
        let ten: Vec<String> = (0..10).map(|i| i.to_string()).collect();
        assert!(parse_files(&json!({"paths": ten})).is_ok());
    }
}
