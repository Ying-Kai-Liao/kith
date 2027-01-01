//! Chrome saves every download into one folder of the mux's, named by guid; a finished one is moved to the folder of
//! the client whose tab made it, and only that client hears of it.

use crate::message::{Message, object, raw};
use crate::mux::State;
use crate::tabs::{ClientId, Owner};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What one client asked for, per browser context (`None`: the default one).
struct Behaviour {
    behavior: String,
    path: Option<PathBuf>,
    events: bool,
    /// The session that asked, as the client names it: its events go there.
    session: Option<String>,
}

struct Download {
    client: ClientId,
    context: Option<String>,
    name: String,
}

pub(crate) struct Downloads {
    staging: PathBuf,
    behaviours: HashMap<(ClientId, Option<String>), Behaviour>,
    running: HashMap<String, Download>,
}

impl Downloads {
    pub fn new(staging: PathBuf) -> Self {
        Self {
            staging,
            behaviours: HashMap::new(),
            running: HashMap::new(),
        }
    }

    /// The mux's own setting, which Chrome keeps per browser context.
    pub fn behaviour(&self, context: Option<&str>) -> Value {
        let mut params = json!({
            "behavior": "allowAndName",
            "downloadPath": self.staging,
            "eventsEnabled": true,
        });
        if let Some(context) = context {
            params["browserContextId"] = context.into();
        }
        params
    }

    pub fn set(
        &mut self,
        client: ClientId,
        context: Option<String>,
        behavior: Option<String>,
        path: Option<String>,
        events: bool,
        session: Option<String>,
    ) -> Result<(), &'static str> {
        let behavior = behavior.ok_or("behavior is required")?;
        let path = path.map(PathBuf::from);
        match behavior.as_str() {
            "allow" | "allowAndName" if !path.as_ref().is_some_and(|p| p.is_absolute()) => {
                return Err("downloadPath must be an absolute path");
            }
            "allow" | "allowAndName" | "deny" | "default" => {}
            _ => return Err("unknown download behavior"),
        }
        let asked = Behaviour {
            behavior,
            path,
            events,
            session,
        };
        self.behaviours.insert((client, context), asked);
        Ok(())
    }

    pub fn owns(&self, client: ClientId, guid: &str) -> bool {
        self.running.get(guid).is_some_and(|d| d.client == client)
    }

    pub fn forget(&mut self, client: ClientId) {
        self.behaviours.retain(|(c, _), _| *c != client);
        self.running.retain(|_, d| d.client != client);
    }

    fn asked(&self, download: &Download) -> Option<&Behaviour> {
        let client = download.client;
        self.behaviours
            .get(&(client, download.context.clone()))
            .or_else(|| self.behaviours.get(&(client, None)))
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Params {
    frame_id: String,
    guid: String,
    suggested_filename: String,
    state: String,
}

impl State {
    pub fn download_begins(&mut self, message: &Message) {
        let params: Params = object(message.params.as_deref()).unwrap_or_default();
        let Some(tab) = self.tabs.tab_of(&params.frame_id) else {
            return;
        };
        // A person's download stays where Chrome put it, and so does one of a client that has left.
        let Owner::Client(client) = tab.owner else {
            return;
        };
        if !self.alive(client) {
            return;
        }
        let context = tab.context.clone();
        let download = Download {
            client,
            context,
            name: params.suggested_filename,
        };
        let deny = self
            .downloads
            .asked(&download)
            .is_some_and(|b| b.behavior == "deny");
        self.tell_owner(&download, message);
        self.downloads.running.insert(params.guid.clone(), download);
        if deny {
            self.tell(
                "Browser.cancelDownload",
                &json!({ "guid": params.guid }),
                None,
            );
        }
    }

    pub fn download_progress(&mut self, message: &Message) {
        let params: Params = object(message.params.as_deref()).unwrap_or_default();
        let done = params.state != "inProgress";
        let download = if done {
            self.downloads.running.remove(&params.guid)
        } else {
            self.downloads.running.get(&params.guid).map(|d| Download {
                client: d.client,
                context: d.context.clone(),
                name: d.name.clone(),
            })
        };
        let Some(download) = download else { return };
        let event = Message {
            method: message.method.clone(),
            params: message.params.clone(),
            ..Message::default()
        };
        if params.state == "completed"
            && let Some(asked) = self.downloads.asked(&download)
            && let Some(folder) = &asked.path
            && asked.behavior.starts_with("allow")
        {
            let name = if asked.behavior == "allow" {
                &download.name
            } else {
                &params.guid
            };
            let from = self.downloads.staging.join(&params.guid);
            if let Some(to) = free_name(folder, name, &params.guid) {
                // Before the event: the client opens the file as soon as it hears it is complete.
                if std::fs::rename(&from, &to).is_ok() {
                    return self.tell_owner(&download, &with_path(event, &to));
                }
                return self.copy_later(download, event, from, to);
            }
        }
        self.tell_owner(&download, &event);
    }

    /// Another file system: copy off the lock, so no one else waits for it, and tell the client after.
    fn copy_later(&self, download: Download, event: Message, from: PathBuf, to: PathBuf) {
        // Taken now, so no other download can pick the same name meanwhile.
        let reserved = std::fs::File::create_new(&to);
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let copied = reserved
                .and_then(|mut to| std::io::copy(&mut std::fs::File::open(&from)?, &mut to));
            let event = match copied {
                Ok(_) => {
                    let _ = std::fs::remove_file(&from);
                    with_path(event, &to)
                }
                Err(_) => event,
            };
            if let Some(shared) = shared.upgrade() {
                shared.with(|s| s.tell_owner(&download, &event));
            }
        });
    }

    fn tell_owner(&mut self, download: &Download, message: &Message) {
        let Some(asked) = self.downloads.asked(download).filter(|b| b.events) else {
            return;
        };
        let event = Message {
            method: message.method.clone(),
            params: message.params.clone(),
            session: asked.session.clone(),
            ..Message::default()
        };
        self.deliver(download.client, &event);
    }
}

fn with_path(mut event: Message, path: &Path) -> Message {
    let mut params: Value = event
        .params
        .as_deref()
        .and_then(|p| serde_json::from_str(p.get()).ok())
        .unwrap_or_default();
    params["filePath"] = json!(path);
    event.params = Some(raw(&params));
    event
}

/// A name in `folder` that no file has. The page chose `name`, so only its last component is used.
fn free_name(folder: &Path, name: &str, guid: &str) -> Option<PathBuf> {
    let name = Path::new(name)
        .file_name()
        .map_or_else(|| guid.into(), PathBuf::from);
    std::fs::create_dir_all(folder).ok()?;
    let stem = name.file_stem()?.to_string_lossy().into_owned();
    let extension = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    let extension = extension.unwrap_or_default();
    (0..1000)
        .map(|n| match n {
            0 => folder.join(&name),
            n => folder.join(format!("{stem} ({n}){extension}")),
        })
        .find(|to| to.symlink_metadata().is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_named_beside_what_is_there_and_never_outside_the_folder() {
        let root = std::env::temp_dir().join(format!("kith-browser-move-{}", std::process::id()));
        let folder = root.join("to");
        std::fs::create_dir_all(&folder).unwrap();
        for expected in ["report.txt", "report (1).txt"] {
            let to = free_name(&folder, "../../report.txt", "guid").unwrap();
            assert_eq!(to, folder.join(expected));
            std::fs::write(to, "x").unwrap();
        }
        assert_eq!(free_name(&folder, "..", "guid"), Some(folder.join("guid")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
