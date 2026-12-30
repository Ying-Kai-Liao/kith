//! The mux against a real headless Chrome, a temporary profile and a site served by the test. Four clients at once
//! work in the one profile: one login, four views, and one of them leaving.
//!
//! In CI a missing Chrome fails the test. Elsewhere it prints why and passes; `KITH_TEST_CHROME` names one to use.
#![cfg(unix)]

use kith_browser::{ClientInfo, Config, Gone, Mux, Owner, framing};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, PipeWriter, Write, pipe};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(60);

fn find_chrome() -> Option<PathBuf> {
    if let Some(chosen) = std::env::var_os("KITH_TEST_CHROME") {
        return Some(chosen.into());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .flat_map(|dir| ["google-chrome", "google-chrome-stable"].map(|name| dir.join(name)))
        .chain(["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into()])
        .find(|candidate| candidate.is_file())
}

/// The Chrome this test started, and its folders. Dropping it kills that process and no other.
struct Chrome {
    child: Child,
    folder: PathBuf,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Its helpers may still be writing for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn launch(program: &Path) -> (Chrome, Mux) {
    let folder = std::env::temp_dir().join(format!("kith-browser-real-{}", std::process::id()));
    let mut command = Command::new("/bin/sh");
    // The pipe is file descriptors 3 (Chrome reads) and 4 (Chrome writes).
    command
        .args(["-c", r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null"#])
        .arg(program)
        .args([
            "--headless=new",
            "--remote-debugging-pipe",
            "--no-first-run",
            "--no-default-browser-check",
            "--use-mock-keychain",
            "--password-store=basic",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-popup-blocking",
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
            "--site-per-process",
            "--mute-audio",
        ])
        .arg(format!(
            "--user-data-dir={}",
            folder.join("profile").display()
        ));
    if cfg!(target_os = "linux") {
        // CI runners do not give Chrome's sandbox the namespaces it wants; the only site is our own.
        command.args(["--no-sandbox", "--disable-dev-shm-usage"]);
    }
    let mut child = command
        .arg("about:blank")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start Chrome");
    let (to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let chrome = Chrome { child, folder };
    let mux = Mux::start(from, to, Config::new(chrome.folder.join("staging"))).expect("mux");
    (chrome, mux)
}

/// `127.0.0.1` is the site; `localhost` is another one, for a frame that is cross-site.
fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream, port));
        }
    });
    port
}

fn answer(mut stream: TcpStream, port: u16) {
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let Some(Ok(request)) = lines.next() else {
        return;
    };
    let mut signed_in = false;
    for line in lines.map_while(Result::ok).take_while(|l| !l.is_empty()) {
        signed_in |= line.to_ascii_lowercase().starts_with("cookie:") && line.contains("login=yes");
    }
    let address = request.split(' ').nth(1).unwrap_or("/");
    let (route, name) = address.split_once("?name=").unwrap_or((address, ""));
    let mut headers = "Content-Type: text/html".to_owned();
    let body = match route {
        "/login" => {
            headers.push_str("\r\nSet-Cookie: login=yes; Path=/; Max-Age=3600");
            "<title>logged in</title>".to_owned()
        }
        "/page" => format!(
            "<title>{name}</title><h1>{}</h1><iframe src=\"http://localhost:{port}/frame?name={name}\"></iframe>",
            if signed_in { "signed in" } else { "signed out" },
        ),
        "/frame" => format!("<title>frame {name}</title>inside {name}"),
        "/download" => {
            headers = format!(
                "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}.txt\""
            );
            format!("file for {name}")
        }
        _ => String::new(),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\n{headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// As much of a CDP client as Playwright's connect needs: it resumes whatever it is attached to.
struct Cdp {
    to: PipeWriter,
    from: Receiver<Value>,
    last: u64,
    events: Vec<Value>,
}

impl Cdp {
    fn connect(mux: &Mux, agent: &str) -> (Self, Receiver<Gone>) {
        let (from_client, to) = pipe().unwrap();
        let (mut from_mux, to_client) = pipe().unwrap();
        let (hang, hung_up) = channel();
        let info = ClientInfo {
            agent: agent.into(),
            run: "1".into(),
        };
        mux.add_client(from_client, to_client, info, move |why| {
            let _ = hang.send(why.clone());
        })
        .expect("add client");
        let (tx, from) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(bytes)) = framing::read(&mut from_mux) {
                if tx.send(serde_json::from_slice(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        (
            Self {
                to,
                from,
                last: 0,
                events: Vec::new(),
            },
            hung_up,
        )
    }

    fn send(&mut self, session: Option<&str>, method: &str, params: Value) -> u64 {
        self.last += 1;
        let mut message = json!({ "id": self.last, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        framing::write(&mut self.to, message.to_string().as_bytes()).unwrap();
        self.last
    }

    /// Takes one message in; a reply is returned, an event is kept.
    fn pump(&mut self, within: Duration) -> Option<Value> {
        let message = self.from.recv_timeout(within).ok()?;
        if message.get("id").is_some() {
            return Some(message);
        }
        if message["method"] == "Target.attachedToTarget" {
            let session = message["params"]["sessionId"].as_str().unwrap().to_owned();
            if message["params"]["targetInfo"]["type"] == "iframe" {
                self.auto_attach(Some(&session));
            }
            self.send(Some(&session), "Runtime.runIfWaitingForDebugger", json!({}));
        }
        self.events.push(message);
        None
    }

    fn auto_attach(&mut self, session: Option<&str>) {
        let params = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true });
        self.send(session, "Target.setAutoAttach", params);
    }

    fn try_call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let id = self.send(session, method, params);
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            if let Some(reply) = self.pump(Duration::from_millis(100))
                && reply["id"] == id
            {
                return match reply.get("error") {
                    Some(error) => Err(error["message"].as_str().unwrap_or_default().to_owned()),
                    None => Ok(reply["result"].clone()),
                };
            }
        }
        panic!("no reply to {method}");
    }

    fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Value {
        self.try_call(session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    fn eval(&mut self, session: &str, expression: &str) -> Value {
        let params =
            json!({ "expression": expression, "userGesture": true, "returnByValue": true });
        // A navigation under way destroys the context it would run in: the caller asks again.
        self.try_call(Some(session), "Runtime.evaluate", params)
            .map_or(Value::Null, |r| r["result"]["value"].clone())
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + WAIT;
        while !done(self) {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            self.pump(Duration::from_millis(100));
        }
    }

    /// Every page it can see, as (target, address).
    fn pages(&mut self) -> Vec<(String, String)> {
        let targets = self.call(None, "Target.getTargets", json!({}));
        targets["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["type"] == "page")
            .map(|t| {
                (
                    t["targetId"].as_str().unwrap().into(),
                    t["url"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    /// Opens a tab as Playwright does and returns its target and session.
    fn new_tab(&mut self, url: &str) -> (String, String) {
        let target = self.call(None, "Target.createTarget", json!({ "url": "about:blank" }));
        let target = target["targetId"].as_str().unwrap().to_owned();
        // Already there when the reply is.
        let session = self
            .events
            .iter()
            .find(|e| {
                e["method"] == "Target.attachedToTarget"
                    && e["params"]["targetInfo"]["targetId"] == target.as_str()
            })
            .expect("attachedToTarget before the reply")["params"]["sessionId"]
            .as_str()
            .unwrap()
            .to_owned();
        self.call(Some(&session), "Page.enable", json!({}));
        self.auto_attach(Some(&session));
        self.call(Some(&session), "Page.navigate", json!({ "url": url }));
        (target, session)
    }

    fn frame_session(&self) -> Option<String> {
        self.events
            .iter()
            .find(|e| {
                e["method"] == "Target.attachedToTarget"
                    && e["params"]["targetInfo"]["type"] == "iframe"
            })
            .and_then(|e| e["params"]["sessionId"].as_str().map(str::to_owned))
    }
}

/// One client's work. Returns its client with its main session, still open.
fn work(
    mux: &Mux,
    port: u16,
    name: &str,
    folder: &Path,
    start: &Barrier,
    popups: &Mutex<()>,
) -> (Cdp, String, Receiver<Gone>) {
    let (mut cdp, hung_up) = Cdp::connect(mux, name);
    cdp.auto_attach(None);
    let downloads = folder.join(name);
    cdp.call(
        None,
        "Browser.setDownloadBehavior",
        json!({ "behavior": "allow", "downloadPath": downloads, "eventsEnabled": true }),
    );
    start.wait();
    let site = format!("http://127.0.0.1:{port}");
    let (_, page) = cdp.new_tab(&format!("{site}/page?name={name}"));
    cdp.until("the page", |c| c.eval(&page, "document.title") == name);
    assert_eq!(
        cdp.eval(&page, "document.querySelector('h1').textContent"),
        "signed in"
    );

    // A popup, one that cannot reach its opener, and one from inside the cross-site frame.
    cdp.until("the frame", |c| {
        c.frame_session()
            .is_some_and(|f| c.eval(&f, "document.title") == format!("frame {name}"))
    });
    let frame = cdp.frame_session().unwrap();
    // One client at a time from here: Chrome answers `window.open` with nothing while any new target in the same
    // renderer process is still paused, and same-site tabs of different clients can share one. Everyone is loaded
    // first, so nobody waits for the turn with a paused target of its own.
    start.wait();
    let turn = popups.lock().unwrap();
    for (kind, on, features) in [
        ("popup-", &page, ""),
        ("noopener-", &page, "noopener"),
        ("framepopup-", &frame, ""),
    ] {
        let wanted = format!("name={kind}{name}");
        cdp.eval(
            on,
            &format!("window.open('{site}/page?{wanted}', '_blank', '{features}'); 1"),
        );
        cdp.until(&wanted, |c| {
            c.pages().iter().any(|(_, url)| url.ends_with(&wanted))
        });
    }
    drop(turn);

    cdp.eval(
        &page,
        &format!("location.href = '/download?name={name}'; 1"),
    );
    cdp.until("the download", |c| {
        c.events.iter().any(|e| {
            e["method"] == "Browser.downloadProgress" && e["params"]["state"] == "completed"
        })
    });
    let saved = std::fs::read_to_string(downloads.join(format!("{name}.txt"))).unwrap();
    assert_eq!(saved, format!("file for {name}"));
    (cdp, page, hung_up)
}

#[test]
fn four_clients_share_a_login_and_nothing_else() {
    let Some(program) = find_chrome() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI must have Chrome: none found"
        );
        eprintln!("skipped: no Chrome found (set KITH_TEST_CHROME)");
        return;
    };
    let port = serve();
    let (chrome, mux) = launch(&program);

    // One client signs in and leaves; the login is the profile's.
    let (mut first, _) = Cdp::connect(&mux, "first");
    first.auto_attach(None);
    let (_, page) = first.new_tab(&format!("http://127.0.0.1:{port}/login"));
    first.until("the login", |c| {
        c.eval(&page, "document.title") == "logged in"
    });
    drop(first);

    let names = ["one", "two", "three", "four"];
    let start = Arc::new(Barrier::new(names.len()));
    let popups = Arc::new(Mutex::new(()));
    let workers: Vec<_> = names
        .map(|name| {
            let (mux, start, folder) = (mux.clone(), Arc::clone(&start), chrome.folder.clone());
            let popups = Arc::clone(&popups);
            std::thread::spawn(move || work(&mux, port, name, &folder, &start, &popups))
        })
        .into_iter()
        .collect();
    let mut clients: Vec<_> = workers
        .into_iter()
        .map(|w| w.join().expect("a client failed"))
        .collect();

    // No cross-talk, in what each can list or was ever told.
    let owned: Vec<Vec<(String, String)>> = clients.iter_mut().map(|(c, ..)| c.pages()).collect();
    for (i, (cdp, ..)) in clients.iter_mut().enumerate() {
        assert_eq!(owned[i].len(), 4, "{}: {:?}", names[i], owned[i]);
        assert!(
            owned[i].iter().all(|(_, url)| url.contains(names[i])),
            "{:?}",
            owned[i]
        );
        for event in cdp
            .events
            .iter()
            .filter(|e| e["method"] == "Target.attachedToTarget")
        {
            let target = &event["params"]["targetInfo"];
            if target["type"] == "page" {
                let id = target["targetId"].as_str().unwrap();
                assert!(
                    owned[i].iter().any(|(t, _)| t == id),
                    "{} was shown {target}",
                    names[i]
                );
            }
        }
        let other = &owned[(i + 1) % names.len()][0].0;
        for method in [
            "Target.attachToTarget",
            "Target.closeTarget",
            "Target.getTargetInfo",
        ] {
            assert!(
                cdp.try_call(None, method, json!({ "targetId": other }))
                    .is_err(),
                "{method}"
            );
        }
    }

    // One client gone: its tabs close and nobody else's.
    let (gone, _, hung_up) = clients.remove(0);
    let gone_id = mux
        .tabs()
        .into_iter()
        .find(|t| t.agent == "one")
        .unwrap()
        .owner;
    assert!(matches!(gone_id, Owner::Client(_)));
    drop(gone);
    assert_eq!(hung_up.recv_timeout(WAIT).unwrap(), Gone::Left);
    let until = Instant::now() + WAIT;
    while mux.tabs().iter().any(|t| t.owner == gone_id) {
        assert!(
            Instant::now() < until,
            "the gone client's tabs are still open"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    for (i, (cdp, page, _)) in clients.iter_mut().enumerate() {
        assert_eq!(cdp.eval(page, "document.title"), names[i + 1]);
        assert_eq!(cdp.pages().len(), 4);
    }

    drop(chrome);
    for (_, _, hung_up) in &clients {
        assert!(matches!(
            hung_up.recv_timeout(WAIT),
            Ok(Gone::ChromeGone(_))
        ));
    }
}
