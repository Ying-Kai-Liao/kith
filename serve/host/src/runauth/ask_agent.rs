//! `askAgent`: the owner run's `ask_agent` tool, for a run with no `owner.sock` of its own (an owner's Codex lane: `kith ask`
//! cannot reach the core from its box).
//!
//! Built as `routines.rs` is: an owner token only, no room exception, refused when the token names a room, and the asking agent
//! comes from the token, never the request. Not on the member or bot method lists, and no device method calls it.
//!
//! `{"token", "method": "askAgent", "agent", "task", "wait"?}` answers `{"ok": true, "state": "started"|"running", "id"}`,
//! `{"ok": true, "state": "answered", "id", "answer"}`, `{"ok": true, "state": "carded"}` or `{"ok": false, "reason":
//! "not-owner"|"room"|"bad-input"|"self"|"unknown-agent"|"declined"|"failed", "detail"}`.
//!
//! Who may be asked without the owner: an agent that reads others' posts (`reads_others` true or missing in its
//! capabilities.yaml) runs held back whoever asks it (the auto cap on Claude, the box on Codex), so it is started at once. An
//! agent that works with full access (`reads_others: false`) could be reached by text this run read from anywhere, so the
//! owner's yes on a card comes first (`mcp__kithpermit__ask_agent`, the agent and the task as its input). A yes inside the live
//! window starts it; a window that passes tells the run to end its turn, the card's resume wakes the lane when the owner
//! answers, and the run's second call with the same agent and task finds the card's yes, used once (`store::card_open`'s once
//! grant: the card's session and its input's key). The auto-mode `consumeOnce` table is not involved.
//!
//! Starting is `kith ask --bg`, as the asking agent, with the answer coming back to the token's conversation; a run that was
//! itself started by a `kith ask` passes its ask id on (`KITH_ASK_ID`), so the delegation chain and its cost cap count this ask.

use super::{Response, RunIdentity, TokenScope};
use crate::hub::Hub;
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The longest a task may be, in characters (the tool says the same).
const TASK_CHARS: usize = 4000;
/// The longest line, in bytes.
const TASK_BYTES: usize = 16 * 1024;
/// How long `wait` holds for the answer, in seconds: less than a long job, so the tool's call stays bounded; the answer
/// still arrives in the conversation after it.
const WAIT_S: u64 = 300;
/// What `kith ask --bg` gets to print its id.
const START_BUDGET: Duration = Duration::from_secs(60);
/// What `kith ask --wait` gets beyond its own timeout to exit.
const WAIT_SLACK_S: u64 = 30;
/// The card's tool name: the same shape as `mcp__kithpermit__ask_helper`, the guest's card for the same act.
pub const CARD_TOOL: &str = "mcp__kithpermit__ask_agent";
/// What a run's session is prefixed with in a token (`ask_identity`).
const SESSION_PREFIX: &str = "run:o:";

#[derive(Debug, PartialEq, Eq)]
pub struct Call {
    pub agent: String,
    pub task: String,
    pub wait: bool,
}

pub fn is_ask_agent_method(m: &str) -> bool {
    m == "askAgent"
}

fn refusal(reason: &str, detail: &str) -> Value {
    json!({"ok": false, "reason": reason, "detail": detail})
}

fn is_agent(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// Checks the request line. Every refusal is `{ok: false, reason, detail}`, as the routines'.
pub fn parse(req: &Value, identity: &RunIdentity) -> Result<Call, Response> {
    let refuse = |reason: &str, detail: &str| Response::Line(refusal(reason, detail));
    if identity.scope != TokenScope::OwnerAsk {
        return Err(refuse("not-owner", "only the owner's own agent can ask other agents from here"));
    }
    if identity.room.is_some() {
        return Err(refuse("room", "another agent can't be asked from a group room"));
    }
    let bad = || refuse("bad-input", "the request is missing something or has the wrong type");
    let agent = req["agent"].as_str().filter(|a| is_agent(a)).ok_or_else(bad)?.to_owned();
    let task = req["task"]
        .as_str()
        .filter(|t| !t.trim().is_empty() && t.len() <= TASK_BYTES && t.chars().count() <= TASK_CHARS)
        .ok_or_else(bad)?
        .to_owned();
    let wait = match &req["wait"] {
        Value::Null => false,
        Value::Bool(b) => *b,
        _ => return Err(bad()),
    };
    Ok(Call { agent, task, wait })
}

/// How an asked agent is held when the owner is not asking it directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// No such agent on this Mac.
    Missing,
    /// `reads_others` true or missing: held back whoever asks it.
    Reader,
    /// `reads_others: false`: works with full access.
    Full,
}

/// What a start is told: the asker is the token's agent, the answer comes back to its conversation, and the chain is the
/// run's own ask when it was started by one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub caller: String,
    pub target: String,
    pub task: String,
    /// The token's conversation, as a `kith ask` caller's session (what its answer wakes).
    pub session: String,
    /// The `kith ask` the run answers (`KITH_ASK_ID`): the chain's parent.
    pub parent: Option<String>,
}

/// The world outside the host's own tables, so tests stand in for it.
pub trait World: Send + Sync {
    fn target(&self, agent: &str) -> Target;
    /// Starts the ask in the background and answers its id.
    fn start(&self, start: &Start) -> Result<String, String>;
    /// The answer of the ask, once it has one within `secs`; `None` while it still runs.
    fn wait(&self, id: &str, secs: u64) -> Result<Option<String>, String>;
}

/// The real thing: the kernel's package files and `kith ask`.
pub struct Kernel;

/// The agent's package, read as the kernel reads it. The folders are the process's own view.
pub fn target_in(agents: &std::path::Path, kernel: &std::path::Path, agent: &str) -> Target {
    let facts = kith_kernel::access::AgentFacts::read(agents, kernel, agent);
    if !facts.exists {
        Target::Missing
    } else if kith_kernel::launch::machine::reads_others(&facts.dir.join("capabilities.yaml")) {
        Target::Reader
    } else {
        Target::Full
    }
}

fn read_all(r: Option<&mut impl std::io::Read>) -> String {
    let mut s = String::new();
    if let Some(r) = r {
        let _ = r.read_to_string(&mut s);
    }
    s
}

/// `kith ask` with the caller named explicitly: nothing of the host's own run is inherited.
fn kith(args: &[&str], envs: &[(&str, &str)], budget: Duration) -> Result<(bool, String, String), String> {
    let bin = crate::agent::hq::bin().ok_or_else(crate::agent::hq::missing)?;
    let mut cmd = Command::new(bin);
    cmd.args(args).envs(crate::kernel::both("VIA", "serve")).envs(crate::kernel::stub_env());
    for k in ["KITH_ASK_ID", "CLAUDE_CODE_SESSION_ID", "KITH_PERSON", "KITH_AGENT"] {
        cmd.env_remove(k);
    }
    cmd.env_remove(super::TOKEN_ENV).env_remove(super::SOCKET_ENV);
    cmd.envs(envs.iter().copied());
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("kith ask: {e}"))?;
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (o, e) =
        (std::thread::spawn(move || read_all(out.as_mut())), std::thread::spawn(move || read_all(err.as_mut())));
    let deadline = Instant::now() + budget;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("kith ask took too long".into());
            }
        }
    };
    Ok((status.success(), o.join().unwrap_or_default(), e.join().unwrap_or_default()))
}

impl World for Kernel {
    fn target(&self, agent: &str) -> Target {
        let folders = crate::core_front::process_folders();
        let kernel = crate::kernel::current_kernel().unwrap_or_else(|| folders.home.join("kernel"));
        target_in(&folders.agents, &kernel, agent)
    }

    fn start(&self, s: &Start) -> Result<String, String> {
        let mut envs = vec![("KITH_AGENT", s.caller.as_str()), ("CLAUDE_CODE_SESSION_ID", s.session.as_str())];
        if let Some(parent) = &s.parent {
            envs.push(("KITH_ASK_ID", parent.as_str()));
        }
        let (ok, out, err) = kith(&["ask", "--bg", s.target.as_str(), "--", s.task.as_str()], &envs, START_BUDGET)?;
        if !ok {
            let said = err.trim();
            return Err(if said.is_empty() { "kith ask failed".into() } else { said.to_owned() });
        }
        // `--bg` prints the id at once; the last word of the output is it.
        out.split_whitespace().last().map(str::to_owned).ok_or_else(|| "kith ask printed no id".into())
    }

    fn wait(&self, id: &str, secs: u64) -> Result<Option<String>, String> {
        let timeout = secs.to_string();
        let budget = Duration::from_secs(secs + WAIT_SLACK_S);
        let (ok, out, err) = kith(&["ask", "--wait", id, "--timeout", timeout.as_str()], &[], budget)?;
        // Exit 3 is "no answer yet" (or the run parked on a card): the answer comes to the conversation later.
        if ok {
            Ok(Some(out.trim().to_owned()))
        } else if err.contains("still running") || err.contains("no answer") {
            Ok(None)
        } else {
            Err(err.trim().to_owned())
        }
    }
}

/// Answers one `askAgent` call for the run `identity` stands for.
pub async fn answer(hub: &Arc<Hub>, identity: &RunIdentity, call: Call) -> Value {
    run(hub, identity, call, Arc::new(Kernel)).await
}

/// [`answer`] with the world as an argument (tests stand in for `kith ask` and the packages).
pub async fn run(hub: &Arc<Hub>, identity: &RunIdentity, call: Call, world: Arc<dyn World>) -> Value {
    if identity.scope != TokenScope::OwnerAsk {
        return refusal("not-owner", "only the owner's own agent can ask other agents from here");
    }
    if identity.room.is_some() {
        return refusal("room", "another agent can't be asked from a group room");
    }
    if call.agent == identity.agent {
        return refusal("self", "an agent can't ask itself");
    }
    let target = {
        let (world, agent) = (world.clone(), call.agent.clone());
        match tokio::task::spawn_blocking(move || world.target(&agent)).await {
            Ok(t) => t,
            Err(_) => return refusal("failed", "the agent could not be looked up"),
        }
    };
    match target {
        Target::Missing => return refusal("unknown-agent", &format!("there is no agent called {}", call.agent)),
        Target::Reader => {}
        Target::Full => {
            // The same agent and task make the same card (the input is its key), so the retry after a late yes finds it.
            let input = json!({"agent": call.agent, "task": call.task});
            let d = crate::cards::request_permission(hub, identity, CARD_TOOL, &input).await;
            if d.waiting {
                return json!({"ok": true, "state": "carded"});
            }
            if !d.allow {
                return refusal("declined", &d.message);
            }
        }
    }
    let start = Start {
        caller: identity.agent.clone(),
        target: call.agent.clone(),
        task: call.task.clone(),
        session: identity.session.strip_prefix(SESSION_PREFIX).unwrap_or(&identity.session).to_owned(),
        parent: identity.reply.as_ref().map(|r| r.to.clone()),
    };
    let id = {
        let world = world.clone();
        match tokio::task::spawn_blocking(move || world.start(&start)).await {
            Ok(Ok(id)) => id,
            Ok(Err(why)) => return refusal("failed", &why),
            Err(_) => return refusal("failed", "the ask did not start"),
        }
    };
    if !call.wait {
        return json!({"ok": true, "state": "started", "id": id});
    }
    let waited = {
        let (world, id) = (world.clone(), id.clone());
        tokio::task::spawn_blocking(move || world.wait(&id, WAIT_S)).await
    };
    match waited {
        Ok(Ok(Some(answer))) => json!({"ok": true, "state": "answered", "id": id, "answer": answer}),
        Ok(Ok(None)) | Err(_) => json!({"ok": true, "state": "running", "id": id}),
        Ok(Err(why)) => refusal("failed", &why),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::api::rig::Rig;
    use crate::runauth::{AskReply, ask_identity};
    use crate::store::CardState;
    use std::sync::Mutex;

    // The kernel's tool waits longer than the longest this host holds a call (a card's whole live window, the start, then
    // the wait), so a slow answer never comes back "not asked" and the agent asks (and cards) twice.
    #[test]
    fn the_kernel_tool_outwaits_the_longest_hold() {
        let hold = crate::cards::WINDOW_MAX_S + START_BUDGET.as_secs() + WAIT_S + WAIT_SLACK_S;
        assert!(
            kith_kernel::permit::ASK_AGENT_CALL_S >= hold + 60,
            "kernel {} s, host up to {hold} s",
            kith_kernel::permit::ASK_AGENT_CALL_S
        );
    }

    /// The agents of the fake world and what was started.
    #[derive(Default)]
    struct Fake {
        targets: Vec<(&'static str, Target)>,
        starts: Mutex<Vec<Start>>,
        answer: Option<&'static str>,
    }

    impl World for Fake {
        fn target(&self, agent: &str) -> Target {
            self.targets.iter().find(|(a, _)| *a == agent).map_or(Target::Missing, |(_, t)| *t)
        }
        fn start(&self, s: &Start) -> Result<String, String> {
            self.starts.lock().unwrap().push(s.clone());
            Ok("bg-1".into())
        }
        fn wait(&self, _: &str, _: u64) -> Result<Option<String>, String> {
            Ok(self.answer.map(str::to_owned))
        }
    }

    fn targets() -> Vec<(&'static str, Target)> {
        vec![("personal", Target::Reader), ("coder", Target::Full), ("house", Target::Reader)]
    }

    fn world() -> Arc<Fake> {
        Arc::new(Fake { targets: targets(), ..Fake::default() })
    }

    fn call(agent: &str, wait: bool) -> Call {
        Call { agent: agent.into(), task: "fix the thing".into(), wait }
    }

    fn owner(session: &str) -> RunIdentity {
        ask_identity("house", session, None)
    }

    fn window(hub: &Hub, seconds: u64) {
        hub.store.kv_set("cards.live_window_s", &seconds.to_string()).unwrap();
    }

    /// The card a call opened, once it is shown or after its window passed.
    async fn open_card(hub: &Hub) -> crate::store::Card {
        for _ in 0..200 {
            if let Some(c) = hub.store.cards_open(None).into_iter().find(|c| c.state != CardState::Pending) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("no card appeared");
    }

    fn spawn(hub: &Arc<Hub>, who: RunIdentity, call: Call, w: &Arc<Fake>) -> tokio::task::JoinHandle<Value> {
        let (hub, w) = (hub.clone(), w.clone());
        tokio::spawn(async move { run(&hub, &who, call, w).await })
    }

    #[tokio::test]
    async fn a_reader_target_runs_at_once_with_no_card_as_the_tokens_agent_and_chain() {
        let r = Rig::new().await;
        let w = world();
        let who = ask_identity("house", "sess-1", AskReply::parse("bg-up", Some("coder")));
        let got = run(&r.hub, &who, call("personal", false), w.clone()).await;
        assert_eq!(got, json!({"ok": true, "state": "started", "id": "bg-1"}));
        assert_eq!(
            *w.starts.lock().unwrap(),
            [Start {
                caller: "house".into(),
                target: "personal".into(),
                task: "fix the thing".into(),
                session: "sess-1".into(),
                parent: Some("bg-up".into()),
            }]
        );
        assert_eq!(r.hub.store.cards_open(None).len(), 0, "no card for a reader");
        // A run that no ask started begins a chain of its own.
        run(&r.hub, &owner("s2"), call("personal", false), w.clone()).await;
        assert_eq!(w.starts.lock().unwrap()[1].parent, None);
    }

    #[tokio::test]
    async fn wait_holds_for_the_answer_and_says_when_there_is_none_yet() {
        let r = Rig::new().await;
        let w = Arc::new(Fake { targets: targets(), answer: Some("done"), ..Fake::default() });
        let got = run(&r.hub, &owner("s"), call("personal", true), w).await;
        assert_eq!(got, json!({"ok": true, "state": "answered", "id": "bg-1", "answer": "done"}));
        let got = run(&r.hub, &owner("s"), call("personal", true), world()).await;
        assert_eq!(got, json!({"ok": true, "state": "running", "id": "bg-1"}));
    }

    #[tokio::test]
    async fn self_and_unknown_agents_are_refused_and_nothing_starts() {
        let r = Rig::new().await;
        let w = world();
        let got = run(&r.hub, &owner("s"), call("house", false), w.clone()).await;
        assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some("self")));
        let got = run(&r.hub, &owner("s"), call("nobody", false), w.clone()).await;
        assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some("unknown-agent")));
        assert!(w.starts.lock().unwrap().is_empty());
        assert_eq!(r.hub.store.cards_open(None).len(), 0);
    }

    #[tokio::test]
    async fn a_full_access_target_asks_the_owner_and_a_yes_in_the_window_starts_it() {
        let r = Rig::new().await;
        r.owner_bot("house");
        window(&r.hub, 20);
        let w = world();
        let pending = spawn(&r.hub, owner("s1"), call("coder", false), &w);
        let card = open_card(&r.hub).await;
        assert_eq!((card.tool.as_str(), card.approver.as_str()), (CARD_TOOL, "owner"));
        assert_eq!(
            serde_json::from_str::<Value>(&card.input).unwrap(),
            json!({"agent": "coder", "task": "fix the thing"})
        );
        assert!(w.starts.lock().unwrap().is_empty(), "nothing runs before the yes");
        crate::cards::answer(&r.hub, card.entry_id.as_ref().unwrap(), Some("allow"), None).unwrap();
        assert_eq!(pending.await.unwrap(), json!({"ok": true, "state": "started", "id": "bg-1"}));
        assert_eq!(w.starts.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_no_says_so_and_nothing_starts() {
        let r = Rig::new().await;
        r.owner_bot("house");
        window(&r.hub, 20);
        let w = world();
        let pending = spawn(&r.hub, owner("s1"), call("coder", false), &w);
        let card = open_card(&r.hub).await;
        crate::cards::answer(&r.hub, card.entry_id.as_ref().unwrap(), Some("deny"), None).unwrap();
        let got = pending.await.unwrap();
        assert_eq!((got["ok"].clone(), got["reason"].as_str()), (json!(false), Some("declined")));
        assert!(w.starts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_yes_after_the_window_lets_the_retry_through_once_and_a_second_call_asks_again() {
        let r = Rig::new().await;
        r.owner_bot("house");
        window(&r.hub, 1);
        let w = world();
        let first = run(&r.hub, &owner("s1"), call("coder", false), w.clone()).await;
        assert_eq!(first, json!({"ok": true, "state": "carded"}));
        let card = open_card(&r.hub).await;
        // The run ends its turn; the yes comes later and is kept for its session.
        crate::cards::run_exited(&r.hub, card.run_id.as_ref().unwrap());
        crate::cards::answer(&r.hub, card.entry_id.as_ref().unwrap(), Some("allow"), None).unwrap();
        assert!(w.starts.lock().unwrap().is_empty());
        // Another conversation gets no use of it.
        let other = run(&r.hub, &owner("other"), call("coder", false), w.clone()).await;
        assert_eq!(other, json!({"ok": true, "state": "carded"}));
        // The run's own retry uses it, once.
        let retry = run(&r.hub, &owner("s1"), call("coder", false), w.clone()).await;
        assert_eq!(retry, json!({"ok": true, "state": "started", "id": "bg-1"}));
        let again = run(&r.hub, &owner("s1"), call("coder", false), w.clone()).await;
        assert_eq!(again, json!({"ok": true, "state": "carded"}), "the yes was spent");
        assert_eq!(w.starts.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_yes_of_this_card_is_not_another_tools() {
        let input = json!({"agent": "coder", "task": "fix the thing"});
        let key = |t: &str| kith_kernel::permit::host_once_key(t, &input).unwrap();
        assert_ne!(key(CARD_TOOL), key("Bash"));
        assert_ne!(key(CARD_TOOL), key("mcp__kithpermit__ask_helper"));
        assert_ne!(
            crate::cards::resource::input_key(CARD_TOOL, &input),
            crate::cards::resource::input_key("mcp__kithpermit__ask_helper", &input)
        );
    }

    #[test]
    fn a_target_is_a_reader_unless_its_capabilities_say_reads_others_false() {
        let dir = std::env::temp_dir().join(format!("kith-ask-agent-{}", uuid::Uuid::new_v4()));
        let agents = dir.join("agents");
        for (name, caps) in [
            ("plain", None),
            ("reader", Some("reads_others: true\n")),
            ("full", Some("tools: []\nreads_others: false  # runs with full access\n")),
        ] {
            std::fs::create_dir_all(agents.join(name)).unwrap();
            std::fs::write(agents.join(name).join("agent.md"), "# a\n").unwrap();
            if let Some(c) = caps {
                std::fs::write(agents.join(name).join("capabilities.yaml"), c).unwrap();
            }
        }
        let kernel = dir.join("kernel");
        assert_eq!(target_in(&agents, &kernel, "plain"), Target::Reader);
        assert_eq!(target_in(&agents, &kernel, "reader"), Target::Reader);
        assert_eq!(target_in(&agents, &kernel, "full"), Target::Full);
        assert_eq!(target_in(&agents, &kernel, "ghost"), Target::Missing);
        assert_eq!(target_in(&agents, &kernel, "../plain"), Target::Missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_real_start_runs_kith_ask_bg_as_the_caller_with_the_chain_and_none_of_the_hosts_own_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let _r = Rig::new().await;
        let dir = std::env::temp_dir().join(format!("kith-ask-agent-stub-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bin, out) = (dir.join("kith"), dir.join("seen"));
        let script = format!(
            "#!/bin/sh\necho \"$KITH_AGENT|$KITH_ASK_ID|$CLAUDE_CODE_SESSION_ID|$KITH_PERSON|$KITH_RUN_TOKEN|$*\" > {}\necho bg-9\n",
            out.display()
        );
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(bin);
        let start = Start {
            caller: "house".into(),
            target: "coder".into(),
            task: "fix the thing".into(),
            session: "acp:chat:thread".into(),
            parent: Some("bg-up".into()),
        };
        let id = tokio::task::spawn_blocking(move || Kernel.start(&start)).await.unwrap();
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = None;
        assert_eq!(id.unwrap(), "bg-9");
        assert_eq!(
            std::fs::read_to_string(&out).unwrap().trim(),
            "house|bg-up|acp:chat:thread|||ask --bg coder -- fix the thing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
