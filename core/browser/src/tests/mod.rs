//! Every routing rule against a Chrome scripted line by line: the test says what Chrome does, and checks what Chrome
//! and each client then get.

mod access;
mod attach;
mod lifecycle;

use crate::framing;
use crate::mux::{ClientInfo, Config, Mux};
use crate::outbox::Gone;
use crate::tabs::ClientId;
use serde_json::{Value, json};
use std::io::{BufReader, PipeWriter, pipe};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

pub struct Chrome {
    from_mux: Receiver<Value>,
    to_mux: PipeWriter,
}

impl Chrome {
    pub fn recv(&mut self) -> Value {
        self.from_mux
            .recv_timeout(WAIT)
            .expect("the mux sent nothing to Chrome")
    }

    pub fn expect(&mut self, method: &str) -> Value {
        let message = self.recv();
        assert_eq!(message["method"], method, "{message}");
        message
    }

    pub fn send(&mut self, message: &Value) {
        framing::write_nul(&mut self.to_mux, message.to_string().into_bytes()).unwrap();
    }

    pub fn reply(&mut self, to: &Value, result: Value) {
        let mut message = json!({ "id": to["id"], "result": result });
        if let Some(session) = to["sessionId"].as_str() {
            message["sessionId"] = session.into();
        }
        self.send(&message);
    }

    pub fn event(&mut self, session: Option<&str>, method: &str, params: Value) {
        let mut message = json!({ "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        self.send(&message);
    }

    /// An `attachedToTarget` that arrives on `on`, for a new session `child`.
    pub fn attach(&mut self, on: &str, child: &str, info: Value) {
        let params = json!({ "sessionId": child, "targetInfo": info, "waitingForDebugger": true });
        self.event(Some(on), "Target.attachedToTarget", params);
    }

    /// The release of `child`: resumed, and detached only after Chrome answered the resume.
    pub fn expect_release(&mut self, on: &str, child: &str) {
        let resume = self.expect("Runtime.runIfWaitingForDebugger");
        assert_eq!(resume["sessionId"], child);
        self.reply(&resume, json!({}));
        let detach = self.expect("Target.detachFromTarget");
        assert_eq!(
            (&detach["sessionId"], &detach["params"]["sessionId"]),
            (&json!(on), &json!(child))
        );
        self.reply(&detach, json!({}));
    }
}

pub struct Client {
    pub id: ClientId,
    /// Its browser session in Chrome.
    pub root: String,
    to_mux: Option<PipeWriter>,
    from_mux: Receiver<Value>,
    pub hung_up: Receiver<Gone>,
    last: u64,
}

impl Client {
    pub fn send_as(&mut self, id: u64, session: Option<&str>, method: &str, params: Value) {
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        self.send_raw(message.to_string().as_bytes());
    }

    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.last += 1;
        self.send_as(self.last, None, method, params);
        self.last
    }

    pub fn send_on(&mut self, session: &str, method: &str, params: Value) -> u64 {
        self.last += 1;
        self.send_as(self.last, Some(session), method, params);
        self.last
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        framing::write(self.to_mux.as_mut().expect("connected"), bytes).unwrap();
    }

    pub fn recv(&mut self) -> Value {
        self.from_mux
            .recv_timeout(WAIT)
            .expect("the client got nothing")
    }

    /// The next message is the reply to `id`, and it is a success.
    pub fn result(&mut self, id: u64) -> Value {
        let message = self.recv();
        assert_eq!(message["id"], id, "{message}");
        assert!(message.get("error").is_none(), "{message}");
        message["result"].clone()
    }

    /// The next message is the reply to `id`, and it is a refusal.
    pub fn refused(&mut self, id: u64) -> String {
        let message = self.recv();
        assert_eq!(message["id"], id, "{message}");
        assert!(message.get("result").is_none(), "{message}");
        message["error"]["message"].as_str().unwrap().to_owned()
    }

    /// Everything the client had been sent before Chrome's answer to a command made now. Chrome's stream is in order,
    /// so whatever Chrome said earlier has been routed by then, and Chrome got nothing else in between.
    pub fn until_now(&mut self, chrome: &mut Chrome) -> Vec<Value> {
        let id = self.send("Browser.getVersion", json!({}));
        let asked = chrome.expect("Browser.getVersion");
        chrome.reply(&asked, json!({}));
        let mut before = Vec::new();
        loop {
            let message = self.recv();
            if message["id"] == id {
                return before;
            }
            before.push(message);
        }
    }

    pub fn leave(&mut self) {
        self.to_mux = None;
    }

    pub fn why(&self) -> Gone {
        self.hung_up.recv_timeout(WAIT).expect("not hung up")
    }

    /// Makes a tab as Chrome does with no auto-attach: discovered, then the reply.
    pub fn new_tab(&mut self, chrome: &mut Chrome, target: &str) {
        let id = self.send("Target.createTarget", json!({ "url": "about:blank" }));
        let create = chrome.expect("Target.createTarget");
        chrome.event(
            None,
            "Target.targetCreated",
            json!({ "targetInfo": page(target) }),
        );
        chrome.reply(&create, json!({ "targetId": target }));
        assert_eq!(self.result(id)["targetId"], target);
    }

    /// Attaches to its own tab; the client is told, and the mux turns focus emulation on.
    pub fn attach(&mut self, chrome: &mut Chrome, target: &str, session: &str) {
        let id = self.send("Target.attachToTarget", json!({ "targetId": target }));
        let asked = chrome.expect("Target.attachToTarget");
        assert_eq!(asked["params"]["flatten"], true);
        chrome.attach(&self.root, session, page(target));
        let focus = chrome.expect("Emulation.setFocusEmulationEnabled");
        assert_eq!(
            (&focus["sessionId"], &focus["params"]["enabled"]),
            (&json!(session), &json!(true))
        );
        chrome.reply(&focus, json!({}));
        chrome.reply(&asked, json!({ "sessionId": session }));
        assert_eq!(self.recv()["method"], "Target.attachedToTarget");
        assert_eq!(self.result(id)["sessionId"], session);
    }
}

pub fn page(target: &str) -> Value {
    json!({ "targetId": target, "type": "page", "url": "about:blank" })
}

pub struct Fake {
    pub mux: Mux,
    pub chrome: Chrome,
    pub downloads: PathBuf,
    clients: u32,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.downloads);
    }
}

pub fn start() -> Fake {
    start_with(20_000, 128 << 20)
}

pub fn start_with(max_queued_messages: usize, max_queued_bytes: usize) -> Fake {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let downloads = std::env::temp_dir().join(format!("kith-browser-{}-{n}", std::process::id()));
    let (from_chrome, to_mux) = pipe().unwrap();
    let (from_mux, to_chrome) = pipe().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(from_mux);
        while let Ok(Some(bytes)) = framing::read_nul(&mut reader) {
            if tx.send(serde_json::from_slice(&bytes).unwrap()).is_err() {
                break;
            }
        }
    });
    let mut chrome = Chrome {
        from_mux: rx,
        to_mux,
    };
    let config = Config {
        downloads: downloads.clone(),
        max_queued_messages,
        max_queued_bytes,
    };
    let starting = std::thread::spawn(move || Mux::start(from_chrome, to_chrome, config));
    for method in ["Target.setDiscoverTargets", "Browser.setDownloadBehavior"] {
        let asked = chrome.expect(method);
        chrome.reply(&asked, json!({}));
    }
    let mux = starting.join().unwrap().unwrap();
    Fake {
        mux,
        chrome,
        downloads,
        clients: 0,
    }
}

impl Fake {
    /// A connected client. `reading` false leaves what the mux writes to it unread.
    pub fn client_reading(&mut self, reading: bool) -> (Client, Option<std::io::PipeReader>) {
        self.clients += 1;
        let n = self.clients;
        let root = format!("root-{n}");
        let (from_client, to_mux) = pipe().unwrap();
        let (mut from_mux, to_client) = pipe().unwrap();
        let (hang, hung_up) = channel();
        let mux = self.mux.clone();
        let info = ClientInfo {
            agent: format!("agent-{n}"),
            run: format!("run-{n}"),
        };
        let adding = std::thread::spawn(move || {
            mux.add_client(from_client, to_client, info, move |why| {
                let _ = hang.send(why.clone());
            })
        });
        let attach = self.chrome.expect("Target.attachToBrowserTarget");
        self.chrome.reply(&attach, json!({ "sessionId": root }));
        let id = adding.join().unwrap().unwrap();
        let (tx, rx) = channel();
        let unread = if reading {
            std::thread::spawn(move || {
                while let Ok(Some(bytes)) = framing::read(&mut from_mux) {
                    if tx.send(serde_json::from_slice(&bytes).unwrap()).is_err() {
                        break;
                    }
                }
            });
            None
        } else {
            Some(from_mux)
        };
        let client = Client {
            id,
            root,
            to_mux: Some(to_mux),
            from_mux: rx,
            hung_up,
            last: 0,
        };
        (client, unread)
    }

    pub fn client(&mut self) -> Client {
        self.client_reading(true).0
    }
}
