//! The shared state and the threads around it: one reader and one writer for Chrome, one of each per client.
//!
//! All routing runs under one lock and never blocks in it: everything outgoing is queued. That keeps the order Chrome
//! sent things in, and Chrome's order is what a client relies on (`attachedToTarget` before the `createTarget` reply).

use crate::commands::Then;
use crate::downloads::Downloads;
use crate::events::Held;
use crate::framing;
use crate::message::{Message, raw};
use crate::outbox::{Gone, Outbox};
use crate::tabs::{ClientId, Owner, Tab, TabId, TabTable};
use serde_json::{Value, json, value::RawValue};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

pub struct Config {
    /// Where Chrome writes a download before it is moved to the asking client's folder. Created if missing.
    pub downloads: PathBuf,
    /// The bounds of one client's outgoing queue.
    pub max_queued_messages: usize,
    pub max_queued_bytes: usize,
}

impl Config {
    pub fn new(downloads: PathBuf) -> Self {
        Self {
            downloads,
            max_queued_messages: 20_000,
            max_queued_bytes: 128 << 20,
        }
    }
}

/// Who a connection is, as far as the tab table records it. Checking that it may connect is the caller's job.
#[derive(Clone, Debug, Default)]
pub struct ClientInfo {
    pub agent: String,
    pub run: String,
}

#[derive(Debug)]
pub(crate) enum Kind {
    /// The browser session the mux attached for the client: the client sees it as "no session".
    Root,
    /// One the client attached itself.
    Browser,
    Target {
        target: String,
        page: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Life {
    Live,
    /// Attached only because auto-attach did: being resumed and detached, never shown to the client.
    Released,
    /// Its tab passed to a person: the client is only told that it detached.
    Leaving,
}

pub(crate) struct Session {
    pub client: ClientId,
    /// The session the attach arrived on, where a detach is sent; `None` for the client's root session.
    pub parent: Option<String>,
    pub kind: Kind,
    pub life: Life,
}

pub(crate) struct Client {
    /// Its browser session in Chrome.
    pub root: String,
    pub outbox: Arc<Outbox>,
    /// Left, but kept until the releases still running under its sessions are done.
    pub gone: bool,
    pub releasing: u32,
    /// (session, target) pairs it was told of, so it also hears of their end.
    pub told: HashSet<(String, String)>,
}

/// A client's command that Chrome has not answered yet.
pub(crate) struct Asked {
    pub client: ClientId,
    pub id: u64,
    /// As the client named it.
    pub session: Option<String>,
    /// The Chrome session it was sent on: a detach there means no reply will come.
    pub via: Option<String>,
    pub then: Then,
}

/// What to do with Chrome's reply to a command of ours.
pub(crate) enum Pending {
    /// A client's command: the reply goes back under its own id and session.
    Client(Asked),
    /// Somebody is waiting for it.
    Wait(Sender<Result<Box<RawValue>, String>>),
    /// `runIfWaitingForDebugger` for a released target: detach only now, because a detach that overtakes the resume
    /// leaves a service worker paused for good.
    Resume {
        client: ClientId,
        child: String,
        parent: String,
    },
    /// The detach that ends a release.
    Detach {
        client: ClientId,
        via: String,
    },
    /// Focus emulation is off on a tab that passed to a person: now detach the client's session.
    Leave {
        session: String,
        parent: String,
    },
    Ignore,
}

pub(crate) struct State {
    chrome: Sender<Vec<u8>>,
    next_id: u64,
    pub pending: HashMap<u64, Pending>,
    pub clients: HashMap<ClientId, Client>,
    next_client: u64,
    pub sessions: HashMap<String, Session>,
    pub tabs: TabTable,
    pub held: Vec<Held>,
    /// The command ids of the `createTarget`s in flight. Ids only grow, so this is also their order.
    pub creating: BTreeSet<u64>,
    pub downloads: Downloads,
    /// Clients whose queue overflowed while something was being routed.
    overflowed: Vec<ClientId>,
    /// For work done off the lock that comes back to route something.
    pub shared: Weak<Shared>,
    dead: Option<String>,
}

impl State {
    /// Sends one command to Chrome and returns the id it went under.
    pub fn send(
        &mut self,
        method: &str,
        params: Option<Box<RawValue>>,
        session: Option<String>,
        pending: Pending,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.pending.insert(id, pending);
        let message = Message {
            id: Some(id),
            method: Some(method.into()),
            params,
            session,
            ..Message::default()
        };
        // Fails only once Chrome's writer is gone, and then the reader ends everything.
        let _ = self.chrome.send(message.bytes());
        id
    }

    pub fn tell(&mut self, method: &str, params: &Value, session: Option<String>) {
        self.send(method, Some(raw(params)), session, Pending::Ignore);
    }

    /// The id the next command will get.
    pub fn upcoming(&self) -> u64 {
        self.next_id + 1
    }

    /// Queues a message for a client that is still there.
    pub fn deliver(&mut self, client: ClientId, message: &Message) {
        let Some(c) = self.clients.get(&client).filter(|c| !c.gone) else {
            return;
        };
        if !c.outbox.push(message.bytes()) {
            self.overflowed.push(client);
        }
    }

    /// The session as a client names it: its root session is no session at all.
    pub fn visible(&self, session: &str) -> Option<String> {
        match self.sessions.get(session) {
            Some(Session {
                kind: Kind::Root, ..
            }) => None,
            _ => Some(session.into()),
        }
    }

    pub fn alive(&self, client: ClientId) -> bool {
        self.clients.get(&client).is_some_and(|c| !c.gone)
    }

    pub fn reply(&mut self, client: ClientId, id: u64, session: Option<String>, result: &Value) {
        let message = Message {
            id: Some(id),
            result: Some(raw(&result)),
            session,
            ..Message::default()
        };
        self.deliver(client, &message);
    }

    pub fn refuse(&mut self, client: ClientId, id: u64, session: Option<String>, why: &str) {
        let code = if why == crate::commands::NO_SESSION {
            -32001
        } else {
            -32000
        };
        let error = raw(&json!({ "code": code, "message": why }));
        let message = Message {
            id: Some(id),
            error: Some(error),
            session,
            ..Message::default()
        };
        self.deliver(client, &message);
    }

    /// The one way a client ends: its tabs close, and nobody else's.
    pub fn drop_client(&mut self, client: ClientId, why: Gone) {
        let Some(c) = self.clients.get_mut(&client).filter(|c| !c.gone) else {
            return;
        };
        c.gone = true;
        c.outbox.finish(why);
        self.close_tabs(client);
        self.downloads.forget(client);
        // What it was holding paused is nobody's now.
        self.flush_held();
        self.retire(client);
    }

    pub fn close_tabs(&mut self, client: ClientId) {
        let targets: Vec<String> = self
            .tabs
            .tabs()
            .filter(|t| t.owner == Owner::Client(client) && crate::may_close(t))
            .map(|t| t.target.clone())
            .collect();
        for target in targets {
            self.tell("Target.closeTarget", &json!({ "targetId": target }), None);
        }
        for context in self.tabs.take_contexts(client) {
            self.tell(
                "Target.disposeBrowserContext",
                &json!({ "browserContextId": context }),
                None,
            );
        }
    }

    /// Detaches a gone client's browser session, once nothing is being released under it.
    pub fn retire(&mut self, client: ClientId) {
        if !self
            .clients
            .get(&client)
            .is_some_and(|c| c.gone && c.releasing == 0)
        {
            return;
        }
        let Some(c) = self.clients.remove(&client) else {
            return;
        };
        self.sessions.retain(|_, s| s.client != client);
        // Chrome answers nothing sent on a session that is detached. What went on the mux's own connection
        // (a tab or context still being made) is answered, and closed then.
        self.pending.retain(
            |_, p| !matches!(p, Pending::Client(a) if a.client == client && a.via.is_some()),
        );
        self.tell(
            "Target.detachFromTarget",
            &json!({ "sessionId": c.root }),
            None,
        );
    }

    pub fn released(&mut self, client: ClientId) {
        if let Some(c) = self.clients.get_mut(&client) {
            c.releasing = c.releasing.saturating_sub(1);
        }
        self.retire(client);
    }

    fn settle(&mut self) {
        while let Some(client) = self.overflowed.pop() {
            self.drop_client(client, Gone::SlowReader);
        }
    }

    fn chrome_gone(&mut self, why: &str) {
        self.dead = Some(why.into());
        for (_, pending) in std::mem::take(&mut self.pending) {
            if let Pending::Client(Asked {
                client,
                id,
                session,
                ..
            }) = pending
            {
                self.refuse(client, id, session, &format!("The browser is gone: {why}"));
            }
        }
        let reason = json!({ "reason": why });
        for client in self.clients.keys().copied().collect::<Vec<_>>() {
            self.deliver(client, &Message::event("Inspector.detached", &reason, None));
        }
        for client in self.clients.values_mut().filter(|c| !c.gone) {
            client.outbox.finish(Gone::ChromeGone(why.into()));
        }
        self.clients.clear();
        self.sessions.clear();
        self.held.clear();
        self.creating.clear();
    }
}

pub(crate) struct Shared {
    state: Mutex<State>,
    ended: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs one routing step, then deals with whoever it overflowed.
    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let out = f(&mut state);
        state.settle();
        out
    }
}

/// One Chrome and its clients. Cloning shares them.
#[derive(Clone)]
pub struct Mux {
    shared: Arc<Shared>,
    max_queued_messages: usize,
    max_queued_bytes: usize,
}

impl Mux {
    /// Takes over Chrome's debugging pipe: `reader` is what Chrome writes, `writer` what it reads. Returns once Chrome
    /// answered.
    pub fn start(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        config: Config,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(&config.downloads)?;
        let (chrome, outgoing) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut writer = writer;
            for message in outgoing {
                if framing::write_nul(&mut writer, message).is_err() {
                    break;
                }
            }
        });
        let state = |shared| State {
            shared,
            chrome,
            next_id: 0,
            pending: HashMap::new(),
            clients: HashMap::new(),
            next_client: 0,
            sessions: HashMap::new(),
            tabs: TabTable::default(),
            held: Vec::new(),
            creating: BTreeSet::new(),
            downloads: Downloads::new(config.downloads),
            overflowed: Vec::new(),
            dead: None,
        };
        let shared = Arc::new_cyclic(|me| Shared {
            state: Mutex::new(state(me.clone())),
            ended: Condvar::new(),
        });
        let reading = Arc::clone(&shared);
        std::thread::spawn(move || read_chrome(&reading, reader));
        let mux = Self {
            shared,
            max_queued_messages: config.max_queued_messages,
            max_queued_bytes: config.max_queued_bytes,
        };
        mux.call("Target.setDiscoverTargets", &json!({ "discover": true }))?;
        let downloads = mux.shared.with(|s| s.downloads.behaviour(None));
        mux.call("Browser.setDownloadBehavior", &downloads)?;
        Ok(mux)
    }

    /// A command of the mux's own, on its root connection.
    fn call(&self, method: &str, params: &Value) -> io::Result<Box<RawValue>> {
        let (tx, rx) = channel();
        self.shared.with(|s| {
            if s.dead.is_none() {
                s.send(method, Some(raw(params)), None, Pending::Wait(tx));
            }
        });
        match rx.recv() {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(why)) => Err(io::Error::other(format!("{method}: {why}"))),
            Err(_) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the browser is gone",
            )),
        }
    }

    /// Serves one client: `reader` and `writer` carry its CDP messages, one per frame (`framing`). `hang_up` is called
    /// once, when the mux is done with the connection; it should close it (for a socket, shut both directions down),
    /// which is also what frees a writer stuck on a client that does not read.
    pub fn add_client(
        &self,
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        info: ClientInfo,
        hang_up: impl FnOnce(&Gone) + Send + 'static,
    ) -> io::Result<ClientId> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Attached {
            session_id: String,
        }
        let result = self.call("Target.attachToBrowserTarget", &json!({}))?;
        let attached: Attached = serde_json::from_str(result.get()).map_err(io::Error::other)?;
        let outbox = Outbox::new(
            self.max_queued_messages,
            self.max_queued_bytes,
            Box::new(hang_up),
        );
        let id = self.shared.with(|s| {
            if s.dead.is_some() {
                return None;
            }
            s.next_client += 1;
            let id = ClientId(s.next_client);
            let session = Session {
                client: id,
                parent: None,
                kind: Kind::Root,
                life: Life::Live,
            };
            s.sessions.insert(attached.session_id.clone(), session);
            s.tabs.client(id, info.agent, info.run);
            let client = Client {
                root: attached.session_id,
                outbox: Arc::clone(&outbox),
                gone: false,
                releasing: 0,
                told: HashSet::new(),
            };
            s.clients.insert(id, client);
            Some(id)
        });
        let Some(id) = id else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the browser is gone",
            ));
        };

        let shared = Arc::downgrade(&self.shared);
        std::thread::spawn(move || {
            let mut writer = writer;
            if !outbox.drain(&mut writer) {
                outbox.fail();
                leave(&shared, id, Gone::Left);
            }
        });
        let shared = Arc::downgrade(&self.shared);
        std::thread::spawn(move || read_client(&shared, id, reader));
        Ok(id)
    }

    /// Every tab a client opened that still exists, with the popups of those.
    pub fn tabs(&self) -> Vec<Tab> {
        self.shared.with(|s| s.tabs.tabs().cloned().collect())
    }

    /// Hands a tab to the person at the browser: it outlives the client, which can no longer see or touch it.
    pub fn hand_to_person(&self, tab: TabId) -> bool {
        self.shared.with(|s| s.hand_to_person(tab))
    }

    pub fn clients(&self) -> usize {
        self.shared
            .with(|s| s.clients.values().filter(|c| !c.gone).count())
    }

    /// Blocks until Chrome's pipe ends and says why.
    pub fn wait(&self) -> String {
        let mut state = self.shared.lock();
        while state.dead.is_none() {
            state = self
                .shared
                .ended
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.dead.clone().unwrap_or_default()
    }
}

fn leave(shared: &Weak<Shared>, client: ClientId, why: Gone) {
    if let Some(shared) = shared.upgrade() {
        shared.with(|s| s.drop_client(client, why));
    }
}

fn read_client(shared: &Weak<Shared>, client: ClientId, mut reader: impl Read) {
    let why = loop {
        let frame = match framing::read(&mut reader) {
            Ok(Some(frame)) => frame,
            _ => break Gone::Left,
        };
        let Some(command) = Message::parse(&frame) else {
            break Gone::Protocol;
        };
        let (Some(id), Some(method)) = (command.id, command.method) else {
            break Gone::Protocol;
        };
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let gone = shared.with(|s| {
            if !s.alive(client) {
                return true;
            }
            s.command(client, id, &method, command.params, command.session);
            false
        });
        if gone {
            return;
        }
    };
    leave(shared, client, why);
}

fn read_chrome(shared: &Arc<Shared>, reader: impl Read) {
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    let why = loop {
        match framing::read_nul(&mut reader) {
            Ok(Some(bytes)) => {
                if let Some(message) = Message::parse(&bytes) {
                    shared.with(|s| s.chrome_said(message));
                }
            }
            Ok(None) => break "Chrome closed its debugging pipe".to_owned(),
            Err(e) => break format!("reading Chrome's debugging pipe failed: {e}"),
        }
    };
    shared.with(|s| s.chrome_gone(&why));
    shared.ended.notify_all();
}
