//! What a client asks for: checked against what it owns, then forwarded, answered here or refused.

use crate::message::{Message, TargetInfo, object, raw};
use crate::mux::{Asked, Kind, Life, Pending, Session, State};
use crate::outbox::Gone;
use crate::policy;
use crate::tabs::{ClientId, Owner, TabId};
use serde::Deserialize;
use serde_json::{Map, Value, json, value::RawValue};

pub(crate) const NO_SESSION: &str = "Session with given id not found.";
const NO_TARGET: &str = "No target with given id found";
const NO_CONTEXT: &str = "Failed to find context with id";
const BAD_PARAMS: &str = "Invalid parameters";

/// What a forwarded command's reply still has to do before the client sees it.
pub(crate) enum Then {
    Nothing,
    /// `createTarget`: the new tab is the client's. With the address it asked for.
    Create(String),
    Context,
    BrowserSession,
    AttachTarget(String),
    /// Cut down to what is the client's.
    Targets,
    Contexts,
    FrameTree(Option<TabId>),
}

/// The parameters routing looks at.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Args {
    target_id: Option<String>,
    session_id: Option<String>,
    browser_context_id: Option<String>,
    guid: Option<String>,
    behavior: Option<String>,
    download_path: Option<String>,
    events_enabled: Option<bool>,
}

impl State {
    pub fn command(
        &mut self,
        client: ClientId,
        id: u64,
        method: &str,
        params: Option<Box<RawValue>>,
        seen: Option<String>,
    ) {
        let Some(c) = self.clients.get(&client) else {
            return;
        };
        let via = seen.clone().unwrap_or_else(|| c.root.clone());
        let Some(session) = self
            .sessions
            .get(&via)
            .filter(|s| s.client == client && s.life == Life::Live)
        else {
            return self.refuse(client, id, seen, NO_SESSION);
        };
        let tab = match &session.kind {
            Kind::Target { target, .. } => self.tabs.tab_of(target).map(|t| t.id),
            _ => None,
        };
        let browser_session = !matches!(session.kind, Kind::Target { .. });
        if !policy::allowed(method, browser_session) {
            return self.refuse(client, id, seen, policy::REFUSED);
        }

        // Only these domains name targets, contexts or downloads; the rest passes through unread.
        let inspected = ["Target.", "Browser.", "Storage."]
            .iter()
            .any(|d| method.starts_with(d))
            || method == "Page.setDownloadBehavior";
        let args = if inspected {
            object::<Args>(params.as_deref())
        } else {
            Some(Args::default())
        };
        let Some(args) = args else {
            return self.refuse(client, id, seen, BAD_PARAMS);
        };
        if let Some(context) = &args.browser_context_id
            && self
                .tabs
                .context_owner(context)
                .is_some_and(|owner| owner != client)
        {
            return self.refuse(client, id, seen, &format!("{NO_CONTEXT} {context}"));
        }
        let target = args.target_id.as_deref();
        let mine = target.is_some_and(|t| self.tabs.owns(client, t));

        let mut params = params;
        let then = match method {
            "Page.bringToFront" | "Browser.setWindowBounds" | "Browser.setContentsSize" => {
                return self.reply(client, id, seen, &json!({}));
            }
            "Target.activateTarget" => {
                return match mine {
                    true => self.reply(client, id, seen, &json!({})),
                    false => self.refuse(client, id, seen, NO_TARGET),
                };
            }
            // Its own tabs, never the browser: `drop_client` closes those.
            "Browser.close" => {
                self.reply(client, id, seen, &json!({}));
                return self.drop_client(client, Gone::Closed);
            }
            "Browser.setDownloadBehavior" | "Page.setDownloadBehavior" => {
                let done = self.downloads.set(
                    client,
                    args.browser_context_id,
                    args.behavior,
                    args.download_path,
                    // The page's form has no switch for events: its events always come.
                    method.starts_with("Page.") || args.events_enabled.unwrap_or(false),
                    seen.clone(),
                );
                return match done {
                    Ok(()) => self.reply(client, id, seen, &json!({})),
                    Err(why) => self.refuse(client, id, seen, why),
                };
            }
            "Browser.cancelDownload" => {
                if !args.guid.is_some_and(|g| self.downloads.owns(client, &g)) {
                    return self.refuse(client, id, seen, "No download item found");
                }
                Then::Nothing
            }
            "Target.createTarget" => {
                let Some(mut object) = object::<Map<String, Value>>(params.as_deref()) else {
                    return self.refuse(client, id, seen, BAD_PARAMS);
                };
                object.insert("background".into(), Value::Bool(true));
                let url = object
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                // On the mux's own connection, so the reply comes even if the asking session ends first.
                let asked = Asked {
                    client,
                    id,
                    session: seen,
                    via: None,
                    then: Then::Create(url),
                };
                let pending = Pending::Client(asked);
                let sent = self.send(method, Some(raw(&object)), None, pending);
                self.creating.insert(sent);
                return;
            }
            "Target.createBrowserContext" => {
                let Some(mut object) = object::<Map<String, Value>>(params.as_deref()) else {
                    return self.refuse(client, id, seen, BAD_PARAMS);
                };
                // The mux disposes of it; Chrome doing so on a detach would take a person's tab with it.
                object.insert("disposeOnDetach".into(), Value::Bool(false));
                let asked = Asked {
                    client,
                    id,
                    session: seen,
                    via: None,
                    then: Then::Context,
                };
                self.send(method, Some(raw(&object)), None, Pending::Client(asked));
                return;
            }
            "Target.disposeBrowserContext" => {
                let Some(context) = args.browser_context_id else {
                    return self.refuse(client, id, seen, BAD_PARAMS);
                };
                if self.tabs.context_owner(&context) != Some(client)
                    || !self.tabs.context_may_close(&context)
                {
                    return self.refuse(client, id, seen, &format!("{NO_CONTEXT} {context}"));
                }
                self.tabs.remove_context(&context);
                Then::Nothing
            }
            "Target.attachToBrowserTarget" => Then::BrowserSession,
            "Target.attachToTarget" => {
                let Some(target) = target.filter(|_| mine) else {
                    return self.refuse(client, id, seen, NO_TARGET);
                };
                params = Some(raw(&json!({ "targetId": target, "flatten": true })));
                Then::AttachTarget(target.to_owned())
            }
            // Flat sessions only: the other kind is spoken through `sendMessageToTarget`.
            "Target.setAutoAttach" => {
                let Some(mut object) = object::<Map<String, Value>>(params.as_deref()) else {
                    return self.refuse(client, id, seen, BAD_PARAMS);
                };
                object.insert("flatten".into(), Value::Bool(true));
                params = Some(raw(&object));
                Then::Nothing
            }
            "Target.closeTarget" => {
                if !mine {
                    return self.refuse(client, id, seen, NO_TARGET);
                }
                Then::Nothing
            }
            "Target.getTargetInfo" | "Browser.getWindowForTarget" => {
                if target.is_some() && !mine {
                    return self.refuse(client, id, seen, NO_TARGET);
                }
                Then::Nothing
            }
            "Target.detachFromTarget" => {
                // By session only, and only one of its own that it was shown.
                let own = args.session_id.as_ref().is_some_and(|s| {
                    self.sessions.get(s).is_some_and(|x| {
                        x.client == client && x.life == Life::Live && !matches!(x.kind, Kind::Root)
                    })
                });
                if !own || target.is_some() {
                    return self.refuse(client, id, seen, NO_SESSION);
                }
                Then::Nothing
            }
            "Target.getTargets" => Then::Targets,
            "Target.getBrowserContexts" => Then::Contexts,
            "Page.getFrameTree" => Then::FrameTree(tab),
            _ => Then::Nothing,
        };
        let asked = Asked {
            client,
            id,
            session: seen,
            via: Some(via.clone()),
            then,
        };
        self.send(method, params, Some(via), Pending::Client(asked));
    }

    /// Chrome answered a client's command.
    pub fn answer(&mut self, sent: u64, asked: Asked, mut reply: Message) {
        let Asked {
            client,
            id,
            session,
            via,
            then,
        } = asked;
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Made {
            target_id: Option<String>,
            browser_context_id: Option<String>,
            session_id: Option<String>,
        }
        let made: Made = object(reply.result.as_deref()).unwrap_or_default();
        let ok = reply.error.is_none();
        match then {
            Then::Nothing => {}
            Then::Create(url) => {
                self.creating.remove(&sent);
                // Already known only if Chrome's own events named its owner, and then they are newer than this.
                if let Some(target) = made
                    .target_id
                    .filter(|t| ok && self.tabs.tab_of(t).is_none())
                {
                    let info = TargetInfo {
                        target_id: target,
                        kind: "page".into(),
                        url,
                        ..TargetInfo::default()
                    };
                    self.adopt(&info, Owner::Client(client));
                }
                // Before the reply: a client looks its tab up as soon as the reply is in.
                self.flush_held();
            }
            Then::Context => {
                if let Some(context) = made.browser_context_id.filter(|_| ok) {
                    if self.alive(client) {
                        self.tabs.add_context(context.clone(), client);
                        // Chrome's download setting is per context: the mux's has to be set on each new one.
                        let behaviour = self.downloads.behaviour(Some(&context));
                        self.tell("Browser.setDownloadBehavior", &behaviour, None);
                    } else {
                        let params = json!({ "browserContextId": context });
                        self.tell("Target.disposeBrowserContext", &params, None);
                    }
                }
            }
            Then::BrowserSession => {
                if let Some(new) = made.session_id.filter(|_| ok && self.alive(client)) {
                    let kind = Kind::Browser;
                    let parent = via.clone();
                    self.sessions.entry(new).or_insert(Session {
                        client,
                        parent,
                        kind,
                        life: Life::Live,
                    });
                }
            }
            Then::AttachTarget(target) => {
                if let Some(new) = made.session_id.filter(|_| ok && self.alive(client)) {
                    let parent = via.clone();
                    let page = self
                        .tabs
                        .tab_of(&target)
                        .is_some_and(|t| t.target == target);
                    let kind = Kind::Target { target, page };
                    self.sessions.entry(new).or_insert(Session {
                        client,
                        parent,
                        kind,
                        life: Life::Live,
                    });
                }
            }
            Then::Targets => {
                self.keep(&mut reply, "targetInfos", |s, v| {
                    let info = TargetInfo::deserialize(v).unwrap_or_default();
                    !info.is_shared_worker()
                        && s.tabs.owner_of(&info) == Some(Owner::Client(client))
                });
            }
            Then::Contexts => {
                self.keep(&mut reply, "browserContextIds", |s, v| {
                    v.as_str()
                        .is_some_and(|c| s.tabs.context_owner(c) == Some(client))
                });
            }
            Then::FrameTree(tab) => {
                let tree = reply
                    .result
                    .as_deref()
                    .and_then(|r| serde_json::from_str(r.get()).ok());
                if let (Some(tab), Some(tree)) = (tab, tree) {
                    self.add_frames(tab, &tree);
                }
            }
        }
        reply.id = Some(id);
        reply.session = session;
        self.deliver(client, &reply);
    }

    /// Filters one list of a reply in place.
    fn keep(&mut self, reply: &mut Message, list: &str, allowed: impl Fn(&Self, &Value) -> bool) {
        let Some(result) = reply.result.as_deref() else {
            return;
        };
        let mut result: Value = serde_json::from_str(result.get()).unwrap_or_default();
        match result.get_mut(list).and_then(Value::as_array_mut) {
            Some(items) => items.retain(|v| allowed(self, v)),
            // A shape we cannot read is shown to nobody.
            None => result = json!({ list: [] }),
        }
        reply.result = Some(raw(&result));
    }

    fn add_frames(&mut self, tab: TabId, tree: &Value) {
        let mut todo = vec![&tree["frameTree"]];
        while let Some(node) = todo.pop() {
            if let Some(frame) = node["frame"]["id"].as_str() {
                self.tabs.add_frame(tab, frame);
            }
            todo.extend(node["childFrames"].as_array().into_iter().flatten());
        }
    }
}
