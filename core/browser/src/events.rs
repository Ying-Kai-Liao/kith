//! What Chrome says: replies go to whoever asked, events only to the owner of what they are about.

use crate::message::{Message, TargetInfo, object, raw};
use crate::mux::{Asked, Kind, Life, Pending, Session, State};
use crate::tabs::{ClientId, Owner, TabId};
use serde::Deserialize;
use serde_json::json;

/// An event about a new page nobody is known to own yet. It may be a `createTarget` still in flight, so it is neither
/// forwarded nor released until every one sent before it has replied.
pub(crate) struct Held {
    /// The session it arrived on.
    session: String,
    target: String,
    /// The session it would attach, for `attachedToTarget`.
    child: Option<String>,
    /// Command ids below this were already in flight.
    before: u64,
    message: Message,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Params {
    session_id: Option<String>,
    target_id: Option<String>,
    target_info: Option<TargetInfo>,
    frame_id: Option<String>,
    frame: Option<Frame>,
}

#[derive(Deserialize)]
struct Frame {
    id: String,
}

impl State {
    pub fn chrome_said(&mut self, message: Message) {
        if let Some(id) = message.id {
            return self.replied(id, message);
        }
        let Some(method) = message.method.clone() else {
            return;
        };
        match message.session.clone() {
            None => self.root_event(&method, &message),
            Some(session) => self.session_event(&session, &method, message),
        }
    }

    fn replied(&mut self, sent: u64, message: Message) {
        match self.pending.remove(&sent) {
            Some(Pending::Client(asked)) => self.answer(sent, asked, message),
            Some(Pending::Wait(tx)) => {
                let answer = match message.error {
                    Some(error) => Err(error.get().to_owned()),
                    None => Ok(message.result.unwrap_or_else(|| raw(&json!({})))),
                };
                let _ = tx.send(answer);
            }
            Some(Pending::Resume {
                client,
                child,
                parent,
            }) => {
                let params = json!({ "sessionId": child });
                let pending = Pending::Detach {
                    client,
                    via: parent.clone(),
                };
                self.send(
                    "Target.detachFromTarget",
                    Some(raw(&params)),
                    Some(parent),
                    pending,
                );
            }
            Some(Pending::Detach { client, .. }) => self.released(client),
            Some(Pending::Leave { session, parent }) => {
                let params = json!({ "sessionId": session });
                self.tell("Target.detachFromTarget", &params, Some(parent));
            }
            Some(Pending::Ignore) | None => {}
        }
    }

    /// Commands sent on a session that is gone get no reply from Chrome.
    fn fail_pending_on(&mut self, session: &str) {
        let lost: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, p)| match p {
                Pending::Client(asked) => asked.via.as_deref() == Some(session),
                Pending::Resume { child, .. } => child == session,
                Pending::Detach { via, .. } => via == session,
                _ => false,
            })
            .map(|(&id, _)| id)
            .collect();
        for sent in lost {
            match self.pending.remove(&sent) {
                Some(Pending::Client(Asked {
                    client,
                    id,
                    session,
                    ..
                })) => {
                    self.refuse(client, id, session, crate::commands::NO_SESSION);
                }
                Some(Pending::Resume { client, .. } | Pending::Detach { client, .. }) => {
                    self.released(client);
                }
                _ => {}
            }
        }
    }

    /// The mux's own connection: it discovers every target, so this is where tabs begin and end.
    fn root_event(&mut self, method: &str, message: &Message) {
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let params: Params = object(message.params.as_deref()).unwrap_or_default();
                let Some(info) = params.target_info.filter(TargetInfo::is_page) else {
                    return;
                };
                if let Some(owner) = self.tabs.owner_of(&info)
                    && self.adopt(&info, owner)
                {
                    self.flush_held();
                }
            }
            "Target.targetDestroyed" => {
                let params: Params = object(message.params.as_deref()).unwrap_or_default();
                if let Some(target) = params.target_id {
                    self.tabs.destroyed(&target);
                    self.held.retain(|h| h.target != target);
                }
            }
            "Browser.downloadWillBegin" => self.download_begins(message),
            "Browser.downloadProgress" => self.download_progress(message),
            _ => {}
        }
    }

    /// Records a page as `owner`'s. One that arrives for a client that already left is closed.
    pub fn adopt(&mut self, info: &TargetInfo, owner: Owner) -> bool {
        let new = self.tabs.adopt(info, owner);
        if let Owner::Client(client) = owner
            && new
            && !self.alive(client)
            && self
                .tabs
                .tab_of(&info.target_id)
                .is_some_and(crate::may_close)
        {
            let params = json!({ "targetId": info.target_id });
            self.tell("Target.closeTarget", &params, None);
        }
        new
    }

    fn session_event(&mut self, on: &str, method: &str, message: Message) {
        let Some(session) = self.sessions.get(on) else {
            return;
        };
        let (client, life) = (session.client, session.life);
        let browser_session = !matches!(session.kind, Kind::Target { .. });
        let tab = match &session.kind {
            Kind::Target { target, .. } => self.tabs.tab_of(target).map(|t| t.id),
            _ => None,
        };
        let params: Params = if method.starts_with("Target.") || method.starts_with("Page.frame") {
            object(message.params.as_deref()).unwrap_or_default()
        } else {
            Params::default()
        };
        match method {
            "Target.attachedToTarget" => return self.attached(on, message),
            "Target.detachedFromTarget" => {
                if let Some(child) = params.session_id {
                    self.detached(on, &child, message);
                }
                return;
            }
            _ => {}
        }
        if life != Life::Live {
            return;
        }
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let Some(info) = params.target_info else {
                    return;
                };
                self.target_news(on, client, info, message);
            }
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                let Some(target) = params.target_id else {
                    return;
                };
                let key = (on.to_owned(), target);
                if self
                    .clients
                    .get(&client)
                    .is_some_and(|c| c.told.contains(&key))
                {
                    self.forward(on, client, message);
                }
            }
            // Nothing else of these two domains reaches a client; downloads are sent again from the mux's own.
            _ if method.starts_with("Target.") || method.starts_with("Browser.") => {}
            _ if browser_session => {}
            _ => {
                let frame = params.frame_id.or(params.frame.map(|f| f.id));
                if let (Some(tab), Some(frame)) = (tab, frame) {
                    self.tabs.add_frame(tab, &frame);
                }
                self.forward(on, client, message);
            }
        }
    }

    fn forward(&mut self, on: &str, client: ClientId, mut message: Message) {
        message.session = self.visible(on);
        self.deliver(client, &message);
    }

    /// A new page with no known owner may still be what a `createTarget` in flight is making.
    fn may_be_new(&self, info: &TargetInfo) -> bool {
        info.is_page()
            && !self.creating.is_empty()
            && info
                .opener_id
                .as_ref()
                .is_none_or(|o| self.held.iter().any(|h| &h.target == o))
    }

    fn hold(&mut self, on: &str, target: &str, child: Option<String>, message: Message) {
        let held = Held {
            session: on.into(),
            target: target.into(),
            child,
            before: self.upcoming(),
            message,
        };
        self.held.push(held);
    }

    /// Looks at every held event again: owned by now, still waiting, or nobody's after all.
    pub fn flush_held(&mut self) {
        for held in std::mem::take(&mut self.held) {
            let Some(client) = self.sessions.get(&held.session).map(|s| s.client) else {
                continue;
            };
            let params: Params = object(held.message.params.as_deref()).unwrap_or_default();
            let Some(info) = params.target_info else {
                continue;
            };
            let waiting = self.alive(client)
                && self.tabs.owner_of(&info).is_none()
                && self
                    .creating
                    .first()
                    .is_some_and(|&first| first < held.before);
            if waiting {
                self.held.push(held);
            } else if held.child.is_some() {
                self.settle_attach(&held.session, held.message, false);
            } else {
                self.target_news_now(&held.session, client, &info, held.message);
            }
        }
    }

    fn target_news(&mut self, on: &str, client: ClientId, info: TargetInfo, message: Message) {
        if self.tabs.owner_of(&info).is_none() && self.may_be_new(&info) {
            return self.hold(on, &info.target_id, None, message);
        }
        self.target_news_now(on, client, &info, message);
    }

    fn target_news_now(&mut self, on: &str, client: ClientId, info: &TargetInfo, message: Message) {
        if info.is_shared_worker() || self.tabs.owner_of(info) != Some(Owner::Client(client)) {
            return;
        }
        if let Some(c) = self.clients.get_mut(&client) {
            c.told.insert((on.into(), info.target_id.clone()));
        }
        self.forward(on, client, message);
    }

    fn attached(&mut self, on: &str, message: Message) {
        self.settle_attach(on, message, true);
    }

    /// Decides one `attachedToTarget`: the client's to see, held, or released.
    fn settle_attach(&mut self, on: &str, message: Message, may_hold: bool) {
        let Some(parent) = self.sessions.get(on) else {
            return;
        };
        let (client, parent_life) = (parent.client, parent.life);
        let parent_target = match &parent.kind {
            Kind::Target { target, .. } => Some(target.clone()),
            _ => None,
        };
        let params: Params = object(message.params.as_deref()).unwrap_or_default();
        let (Some(child), Some(info)) = (params.session_id, params.target_info) else {
            return;
        };

        if parent_life != Life::Live || !self.alive(client) || info.is_shared_worker() {
            return self.release(client, child, on);
        }
        let parent = Some(on.to_owned());
        // Only the answer to this session's own `attachToBrowserTarget` announces one.
        let kind = if info.kind == "browser" {
            Kind::Browser
        } else if let (Some(of), false) = (&parent_target, info.is_page()) {
            // A frame or worker of a page that is already the client's.
            if info.kind == "iframe"
                && let Some(tab) = self.tabs.tab_of(of).map(|t| t.id)
            {
                self.tabs.add_frame(tab, &info.target_id);
            }
            Kind::Target {
                target: info.target_id.clone(),
                page: false,
            }
        } else {
            match self.tabs.owner_of(&info) {
                Some(Owner::Client(owner)) if owner == client => {
                    if info.is_page() {
                        self.adopt(&info, Owner::Client(client));
                    }
                    Kind::Target {
                        target: info.target_id.clone(),
                        page: info.is_page(),
                    }
                }
                None if may_hold && self.may_be_new(&info) => {
                    return self.hold(on, &info.target_id, Some(child), message);
                }
                _ => return self.release(client, child, on),
            }
        };
        let page = matches!(kind, Kind::Target { page: true, .. });
        self.sessions.insert(
            child.clone(),
            Session {
                client,
                parent,
                kind,
                life: Life::Live,
            },
        );
        if page {
            // A tab behind another counts as hidden: without this each mouse event on it takes seconds and no frame
            // is drawn. Only for a client's tabs: a person's page would think it is always being looked at.
            self.tell(
                "Emulation.setFocusEmulationEnabled",
                &json!({ "enabled": true }),
                Some(child),
            );
        }
        self.forward(on, client, message);
    }

    /// Lets go of a target that auto-attach paused for a client it is not: resume it, wait for the reply, detach.
    fn release(&mut self, client: ClientId, child: String, parent: &str) {
        let session = Session {
            client,
            parent: Some(parent.into()),
            kind: Kind::Target {
                target: String::new(),
                page: false,
            },
            life: Life::Released,
        };
        self.sessions.insert(child.clone(), session);
        if let Some(c) = self.clients.get_mut(&client) {
            c.releasing += 1;
        }
        let pending = Pending::Resume {
            client,
            child: child.clone(),
            parent: parent.into(),
        };
        self.send(
            "Runtime.runIfWaitingForDebugger",
            None,
            Some(child),
            pending,
        );
    }

    fn detached(&mut self, on: &str, child: &str, message: Message) {
        self.held.retain(|h| h.child.as_deref() != Some(child));
        let gone = self.sessions.remove(child);
        self.fail_pending_on(child);
        self.drop_sessions_under(child);
        let Some(gone) = gone else { return };
        // It was shown to the client, so its end is too.
        if gone.life != Life::Released {
            self.forward(on, gone.client, message);
        }
    }

    /// Chrome ends the sessions attached through a session without saying so on it.
    fn drop_sessions_under(&mut self, session: &str) {
        let mut todo = vec![session.to_owned()];
        while let Some(parent) = todo.pop() {
            let children: Vec<String> = self
                .sessions
                .iter()
                .filter(|(_, s)| s.parent.as_deref() == Some(&parent))
                .map(|(id, _)| id.clone())
                .collect();
            for child in &children {
                self.sessions.remove(child);
                self.held.retain(|h| h.session != *child);
                self.fail_pending_on(child);
            }
            todo.extend(children);
        }
    }

    pub fn hand_to_person(&mut self, tab: TabId) -> bool {
        if !self.tabs.set_owner(tab, Owner::Person) {
            return false;
        }
        let sessions: Vec<(String, bool, Option<String>)> = self
            .sessions
            .iter()
            .filter_map(|(id, s)| match &s.kind {
                Kind::Target { target, page } if s.life == Life::Live => {
                    let on_tab = self.tabs.tab_of(target).is_some_and(|t| t.id == tab);
                    on_tab.then(|| (id.clone(), *page, s.parent.clone()))
                }
                _ => None,
            })
            .collect();
        // With what hangs under them (a worker's session names no frame of the tab), from this moment on.
        let mut under: Vec<String> = sessions.iter().map(|(id, ..)| id.clone()).collect();
        while let Some(session) = under.pop() {
            if let Some(s) = self.sessions.get_mut(&session) {
                s.life = Life::Leaving;
            }
            under.extend(
                self.sessions
                    .iter()
                    .filter(|(_, s)| s.life == Life::Live && s.parent.as_deref() == Some(&session))
                    .map(|(id, _)| id.clone()),
            );
        }
        for (session, page, parent) in sessions {
            let Some(parent) = parent else { continue };
            if page {
                let off = raw(&json!({ "enabled": false }));
                let pending = Pending::Leave {
                    session: session.clone(),
                    parent,
                };
                self.send(
                    "Emulation.setFocusEmulationEnabled",
                    Some(off),
                    Some(session),
                    pending,
                );
            } else {
                let params = json!({ "sessionId": session });
                self.tell("Target.detachFromTarget", &params, Some(parent));
            }
        }
        true
    }
}
