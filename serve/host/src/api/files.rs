use super::str_arg;
use crate::chat::files::{self, SharedFile};
use crate::hub::Hub;
use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub async fn read(hub: &Arc<Hub>, body: &Value) -> Result<Value> {
    // Set by `member_call` alone, for a message of a group room: the room's rules decide what they open.
    let result = match body["asRoomPerson"].as_str() {
        Some(person) => crate::chat::room_post::read_file(hub, person, body).await,
        None => read_file(hub, body).await,
    };
    if let Err(e) = &result {
        // The reason only, never a file's contents: a refused picture used to leave no trace in host.log.
        tracing::warn!(method = "readFile", reason = %e, "file read refused");
    }
    result
}

async fn read_file(hub: &Arc<Hub>, body: &Value) -> Result<Value> {
    let entry = hub.store.entry(str_arg(body, "entryId")?).ok_or_else(|| anyhow!("unknown file message"))?;
    ensure!(entry.kind == crate::store::EntryKind::Agent.as_str() && entry.data["final"] == true, "not a file message");
    // A room's file is its member's message in the room: the files are the room's, and it opens while the room lives,
    // whoever sent it has left or not.
    match hub.store.bot(&entry.bot_id)? {
        Some(room) if room.config.is_group() => ensure!(!room.deleted, "unknown room"),
        row => {
            // A run's outbox item (a routine's report, an app send) has no author: it is the agent's own message here.
            let author = entry.data["author"]
                .as_str()
                .or_else(|| entry.data["outbox"].is_object().then_some(entry.bot_id.as_str()));
            let author = author.ok_or_else(|| anyhow!("missing file author"))?;
            ensure!(entry.bot_id == author, "not a bot chat file");
            ensure!(row.is_some_and(|row| !row.deleted), "unknown bot");
        }
    }
    let id = str_arg(body, "fileId")?;
    // A page post's page and picture are kept in the post, not in the message's list (the picture would show as a
    // download card; the reply a finished turn leaves has no list at all). Only that post's own two files.
    let meta = match entry.data["files"].as_array().and_then(|files| files.iter().find(|meta| meta["id"] == id)) {
        Some(meta) => meta.clone(),
        None => hub
            .store
            .page_post_file(&entry.bot_id, &entry.id, id)?
            .ok_or_else(|| anyhow!("file does not belong to this message"))?,
    };
    chunk(&entry.bot_id, meta, body).await
}

/// The chunk at `body.offset` of the file `meta` of the chat `chat`, once the caller may open it.
pub(crate) async fn chunk(chat: &str, meta: Value, body: &Value) -> Result<Value> {
    let meta: SharedFile = serde_json::from_value(meta)?;
    let offset = body["offset"].as_u64().ok_or_else(|| anyhow!("offset must be a nonnegative integer"))?;
    let root = files::root(chat);
    let size = meta.size;
    let data = crate::watchdog::blocking("file-read", move || {
        files::read(&root, &meta, offset).map_err(|e| if lost(&root, &meta) { gone(&e) } else { e })
    })
    .await??;
    Ok(json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size}))
}

/// Whether the stored copy is missing, or is a file of another size than the one sent.
fn lost(root: &Path, meta: &SharedFile) -> bool {
    let Ok(at) = files::stored_path(root, meta) else { return false };
    match std::fs::symlink_metadata(at) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(found) => found.is_file() && found.len() != meta.size,
    }
}

/// What the reader is told of a lost file. The reason stays in the log: it can hold a path on this computer.
fn gone(why: &anyhow::Error) -> anyhow::Error {
    tracing::warn!(method = "readFile", reason = %format!("{why:#}"), "a sent file is gone or damaged");
    super::UserError("That file is no longer on the host computer.".into()).into()
}
