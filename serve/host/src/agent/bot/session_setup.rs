//! What a chat on an engine other than Claude is set to once its session exists: the model, then the effort, after
//! `session/new` and after `session/load` alike (a loaded session keeps what it had, not what the agent says now). The
//! permission mode is set and judged before them (`session_mode`). Each value is the one of the launch this start uses,
//! so a move to another account or engine takes its own. Claude takes model and effort in `_meta`, so it never comes
//! here.
//!
//! Only a start comes here: a warm owner session is reused before any launch, so a changed model or effort waits for
//! the next process start, as on Claude. A launch that names no model or effort selects nothing: a resumed session
//! keeps the one it had.

use super::launch::{REQUEST_TIMEOUT, select_model, timed_request};
use super::{Actor, NoticeStyle};
use crate::agent::acp::{self, Acp, FailureKind};
use crate::agent::hq;
use crate::store::{BotConfig, Lane, lane_key};
use anyhow::{Result, bail};
use kith_kernel::engines;
use serde_json::{Value, json};

impl Actor {
    /// Sets up session `sid`, which `session/new` or `session/load` answered `res` for. An error ends the start and the
    /// process with it: left warm, the next message would be prompted in a session that was never set up.
    pub(super) async fn set_up_session(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<()> {
        let done = self.apply_setup(sid, res, launch).await;
        if done.is_err()
            && let Some(conn) = self.conn.take()
        {
            conn.acp.kill().await;
        }
        done
    }

    /// Drops the stored id of `made`, a session just made and not kept, from where `hq_set_session` put it: a backup's
    /// own list, else the agent's, which a backup's failure must leave alone. The place goes back to the session the
    /// start set `aside` to make it (another account's, one not isolated), or to the one dropped as wider: the next
    /// start checks it again, makes a new session and tells it the earlier messages. Nothing else keeps the id, so
    /// New session, another folder or a deletion drop it as they drop any.
    pub(super) fn forget_new_session(&mut self, slot: Option<&str>, made: &str, aside: Option<&str>) {
        match &self.serving {
            None => {
                // A thread's session can be dropped by another actor during the start (`reset_place`): nothing comes
                // back then.
                if let Some(root) = slot {
                    let key = lane_key("session", &self.cfg.id, &Lane::in_thread(&self.cfg.id, root));
                    if self.hub.store.kv_get(&key).is_some_and(|stored| stored != made) {
                        self.thread_sessions.remove(root);
                        return;
                    }
                }
                let was = aside.or_else(|| self.dropped_wider(slot)).map(str::to_owned);
                self.set_session(slot, was.as_deref());
            }
            Some(entry) => {
                self.backup_sessions.remove(&(entry.clone(), slot.unwrap_or_default().to_owned()));
            }
        }
    }

    async fn apply_setup(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<()> {
        let Some(conn) = self.conn.as_ref() else { bail!("agent not running") };
        let acp = conn.acp.clone();
        for text in select(&acp, res, sid, &self.cfg, launch.model.as_deref(), launch.effort.as_deref()).await? {
            self.notice(&text, NoticeStyle::Info);
        }
        Ok(())
    }
}

/// Selects the model, then the effort from the options the model change returned. A refusal leaves the engine's default
/// and comes back as a line for the chat; an agent that stopped answering or exited is an error.
async fn select(
    acp: &Acp,
    res: &Value,
    sid: &str,
    cfg: &BotConfig,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Vec<String>> {
    let mut notices = Vec::new();
    let mut current = res.clone();
    if let Some(model) = model.filter(|m| !m.is_empty()) {
        // The launch's model, not the bot's own copy, and none of the options that copy chose for its model.
        let mut cfg = cfg.clone();
        cfg.model = Some(model.to_owned());
        cfg.model_options.clear();
        match select_model(acp, res, sid, &cfg).await {
            Ok(answer) => current = answer,
            Err(e) if gone(&e) => return Err(e),
            Err(e) => notices.push(format!("{e:#}. This chat goes on without it.")),
        }
    }
    let Some(effort) = effort.filter(|e| !e.is_empty()) else { return Ok(notices) };
    let options = current["configOptions"].as_array();
    let Some(option) = options.and_then(|o| o.iter().find(|o| o["category"] == "thought_level")) else {
        // Not a refusal: the engine has no such setting, and saying so on every start would only be noise.
        tracing::info!(effort, "this engine takes no effort over ACP");
        return Ok(notices);
    };
    // Flat `{value}` entries, or groups of them; an option that lists none takes any value.
    let listed: Vec<&str> = option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|item| item["options"].as_array().map_or_else(|| vec![item], |group| group.iter().collect()))
        .filter_map(|item| item["value"].as_str())
        .collect();
    let value = engines::effort_for(effort, &listed);
    if !listed.is_empty() && !listed.contains(&value) {
        notices.push(format!("This model has no effort {effort}. This chat goes on without it."));
        return Ok(notices);
    }
    let Some(id) = option["id"].as_str() else { return Ok(notices) };
    let params = json!({"sessionId": sid, "configId": id, "value": value});
    match timed_request(acp, "session/set_config_option", params, REQUEST_TIMEOUT).await {
        Ok(_) => {}
        Err(e) if gone(&e) => return Err(e),
        Err(e) => notices.push(format!("Couldn't set effort {value}: {e:#}. This chat goes on without it.")),
    }
    Ok(notices)
}

/// The agent process is no longer there to go on with.
pub(super) fn gone(e: &anyhow::Error) -> bool {
    e.downcast_ref::<acp::Failure>().is_some_and(|f| matches!(f.kind, FailureKind::Timeout | FailureKind::Exited))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::agent::acp::Incoming;
    use std::sync::Arc;

    /// Answers `session/set_config_option` for a model or effort; a value `refused` or `high` for the model `stubborn`
    /// gets an error, `silent` nothing, and on `exit` the agent goes away.
    const AGENT: &str = r#"
import json, sys
model = None
for line in sys.stdin:
    m = json.loads(line)
    p = m.get("params", {})
    open(sys.argv[1], "a").write(json.dumps([m["method"], p.get("configId"), p.get("value")]) + "\n")
    if p.get("value") == "silent":
        continue
    if p.get("value") == "exit":
        sys.exit(1)
    reply = {"jsonrpc": "2.0", "id": m["id"]}
    if p.get("configId") == "model":
        model = p.get("value")
    if p.get("value") == "refused" or (model == "stubborn" and p.get("value") == "high"):
        reply["error"] = {"code": -32602, "message": "Invalid params"}
    else:
        levels = ["low", "xhigh"] if p.get("value") == "small" else ["low", "high", "max"]
        reply["result"] = {"configOptions": [
            {"id": "model", "category": "model", "type": "select", "options": []},
            {"id": "reasoning_effort", "category": "thought_level", "type": "select",
             "options": [{"value": v} for v in levels]}]}
    print(json.dumps(reply), flush=True)
"#;

    struct Fake {
        acp: Arc<Acp>,
        dir: std::path::PathBuf,
        /// Kept open: the client stops reading once nobody listens.
        _incoming: tokio::sync::mpsc::UnboundedReceiver<Incoming>,
    }

    impl Fake {
        fn start() -> Self {
            let dir = std::env::temp_dir().join(format!("kith-setup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("agent.py"), AGENT).unwrap();
            let (acp, incoming) = Acp::spawn("python3 -u agent.py calls", &dir.to_string_lossy(), &[]).unwrap();
            Self { acp, dir, _incoming: incoming }
        }

        async fn select(&self, model: Option<&str>, effort: Option<&str>) -> Result<Vec<String>> {
            self.select_listing(&[], model, effort).await
        }

        /// [`Self::select`] on a session whose own answer lists these effort levels (none: no effort option).
        async fn select_listing(
            &self,
            levels: &[&str],
            model: Option<&str>,
            effort: Option<&str>,
        ) -> Result<Vec<String>> {
            let cfg: BotConfig =
                serde_json::from_value(json!({"id": "b1", "name": "house", "backend": "codex"})).unwrap();
            let mut res =
                json!({"configOptions": [{"id": "model", "category": "model", "type": "select", "options": []}]});
            if !levels.is_empty()
                && let Some(options) = res["configOptions"].as_array_mut()
            {
                let values: Vec<Value> = levels.iter().map(|v| json!({"value": v})).collect();
                options.push(json!({"id": "reasoning_effort", "category": "thought_level", "options": values}));
            }
            select(&self.acp, &res, "s1", &cfg, model, effort).await
        }

        fn calls(&self) -> Vec<(String, String)> {
            let text = std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default();
            let row = |l: &str| serde_json::from_str::<Value>(l).unwrap();
            text.lines()
                .map(row)
                .map(|r| (r[1].as_str().unwrap().to_owned(), r[2].as_str().unwrap().to_owned()))
                .collect()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn call(id: &str, value: &str) -> (String, String) {
        (id.to_owned(), value.to_owned())
    }

    #[tokio::test]
    async fn the_effort_comes_from_what_the_model_change_returned() {
        let fake = Fake::start();
        assert_eq!(fake.select(Some("small"), Some("max")).await.unwrap(), Vec::<String>::new());
        assert_eq!(fake.calls(), [call("model", "small"), call("reasoning_effort", "xhigh")]);
    }

    #[tokio::test]
    async fn a_refused_model_is_a_notice_and_the_effort_is_still_set_if_offered() {
        let fake = Fake::start();
        let notices = fake.select_listing(&["low", "high"], Some("refused"), Some("high")).await.unwrap();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].starts_with("Couldn't select model refused"), "{notices:?}");
        assert_eq!(fake.calls(), [call("model", "refused"), call("reasoning_effort", "high")]);
    }

    #[tokio::test]
    async fn an_effort_the_model_does_not_list_is_a_notice_and_is_not_sent() {
        let fake = Fake::start();
        let notices = fake.select(Some("big"), Some("medium")).await.unwrap();
        assert_eq!(notices, ["This model has no effort medium. This chat goes on without it."]);
        assert_eq!(fake.calls(), [call("model", "big")]);
    }

    #[tokio::test]
    async fn a_listed_effort_the_agent_refuses_is_a_notice() {
        let fake = Fake::start();
        let notices = fake.select(Some("stubborn"), Some("high")).await.unwrap();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].starts_with("Couldn't set effort high"), "{notices:?}");
        assert_eq!(fake.calls(), [call("model", "stubborn"), call("reasoning_effort", "high")]);
    }

    #[tokio::test]
    async fn nothing_named_selects_nothing() {
        let fake = Fake::start();
        assert_eq!(fake.select(None, Some("")).await.unwrap(), Vec::<String>::new());
        assert_eq!(fake.calls(), Vec::new());
    }

    #[tokio::test]
    async fn an_agent_that_exits_is_an_error() {
        let fake = Fake::start();
        let error = fake.select(Some("exit"), Some("high")).await.unwrap_err();
        assert!(gone(&error), "{error:#}");
    }

    #[tokio::test]
    async fn an_agent_that_stops_answering_is_an_error() {
        let fake = Fake::start();
        // Answered once first, so the process is up before the clock stops.
        fake.select(Some("big"), None).await.unwrap();
        tokio::time::pause();
        let error = fake.select(Some("silent"), Some("high")).await.unwrap_err();
        assert!(super::super::launch::timed_out(&error), "{error:#}");
        // The clock may fire before the agent logged the request, so only what came after it is asked.
        assert!(fake.calls().iter().all(|c| c.0 == "model"), "no effort is sent after it");
    }
}
