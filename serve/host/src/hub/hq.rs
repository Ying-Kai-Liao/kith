//! The roster of hq agents: each agent `hq ls --json` lists is a bot (see `agent::hq`). The host looks at startup,
//! every [`EVERY`] and when the app asks (`syncHqBots`).

use super::Hub;
use crate::LockExt as _;
use crate::agent::hq::{self, AgentExt as _, HqAgent};
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How often the host looks again. An agent made with `hq` shows up within this, or at once on `syncHqBots`.
const EVERY: Duration = Duration::from_secs(300);

/// Kv key: the bot was hidden because its agent left `hq ls` (a bot the user hid is not shown again).
pub(crate) fn gone_key(bot: &str) -> String {
    format!("hq.gone.{bot}")
}

/// Kv key: the bot's `tasks: false`, which every hq bot was created with until tasks became the default, was turned on once.
fn tasks_key(bot: &str) -> String {
    format!("hq.tasks.{bot}")
}

/// What one sync did, by agent name.
#[derive(Debug, Default, PartialEq)]
pub struct Synced {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub hidden: Vec<String>,
    pub unhidden: Vec<String>,
    /// Agents whose bot couldn't be brought up to date (logged); the rest of the sync went on.
    pub failed: Vec<String>,
}

impl Synced {
    pub fn json(&self) -> Value {
        json!({"created": self.created, "updated": self.updated, "hidden": self.hidden, "unhidden": self.unhidden, "failed": self.failed})
    }
}

/// Looks every [`EVERY`], starting now. Runs on the host's runtime for as long as it lives.
pub fn start(hub: &Arc<Hub>) {
    // Unit tests build hubs of their own and must never reach the hq on this computer.
    if cfg!(test) {
        return;
    }
    crate::remote::members::start_mirror(hub);
    crate::api::invite_undo::start(hub);
    let hub = hub.clone();
    tokio::spawn(async move {
        loop {
            if let Err(error) = hub.sync_hq_bots().await {
                tracing::info!(error = format!("{error:#}"), "hq bots not synced");
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

impl Hub {
    /// Finds hq (see [`hq::bin`]) and syncs the bots with `hq ls --json`. Fails, with one line to log, when there is
    /// no hq or it can't list: the bots already there stay as they are.
    pub async fn sync_hq_bots(self: &Arc<Self>) -> Result<Synced> {
        let Some(bin) = tokio::task::spawn_blocking(hq::bin).await? else {
            anyhow::bail!("{}", hq::missing());
        };
        self.sync_hq_bots_with(&bin).await
    }

    pub async fn sync_hq_bots_with(self: &Arc<Self>, bin: &Path) -> Result<Synced> {
        // Startup and the API can ask at once; one at a time, so an agent never gets two bots, and the lock is
        // taken before listing so an older answer can't be applied after a newer one.
        let _one = self.hq_sync.lock().await;
        let agents = hq::list(bin).await?;
        // The core's renames first: the old bots move to the new name before the roster looks, or it would make a second
        // bot and hide the first for a folder that is gone. One that fails is logged; the roster sync goes on.
        if let Err(error) = self.follow_renames(&agents).await {
            tracing::warn!(error = format!("{error:#}"), "agent renames not applied");
        }
        // Rosters carry each place's folder; knowing the projects now lets them name a project's path.
        tokio::spawn(async { drop(hq::projects(true).await) });
        let hub = self.clone();
        tokio::task::spawn_blocking(move || hub.apply_hq_agents(&agents)).await?
    }

    /// Brings the bots to `agents`: a new agent gets a bot; a known one keeps what the user set and takes hq's
    /// description and folder; one that left `hq ls` is hidden, and shown again when it comes back.
    pub(super) fn apply_hq_agents(self: &Arc<Self>, agents: &[HqAgent]) -> Result<Synced> {
        let mut done = Synced::default();
        let rows = self.store.bots()?;
        for agent in agents {
            // One agent's failure is logged and the rest still sync.
            if let Err(error) = self.apply_hq_agent(agent, &rows, &mut done) {
                tracing::warn!(agent = %agent.name, error = format!("{error:#}"), "hq agent not synced");
                done.failed.push(agent.name.clone());
            }
        }
        for row in &rows {
            let Some(name) = row.config.hq_agent.as_deref() else { continue };
            let listed = agents.iter().any(|a| a.name == name && a.runnable() && Path::new(&a.home).is_dir());
            if listed || !row.is_hq_live() || row.config.hidden {
                continue;
            }
            match self.hide_gone_bot(row) {
                Ok(()) => done.hidden.push(name.to_owned()),
                Err(error) => {
                    tracing::warn!(agent = %name, error = format!("{error:#}"), "gone hq bot not hidden");
                    if !done.failed.iter().any(|f| f == name) {
                        done.failed.push(name.to_owned());
                    }
                }
            }
        }
        Ok(done)
    }

    /// Hides a bot whose agent left `hq ls`. Not through `update_bot`: its folder may be gone (the agent was renamed
    /// or removed), which `validate` refuses for an edit, and a hide must not wait for a folder. A running turn goes
    /// on: hiding only takes the bot off the roster.
    fn hide_gone_bot(&self, row: &crate::store::BotRow) -> Result<()> {
        let id = &row.config.id;
        self.store.kv_set(&gone_key(id), "1")?;
        let hidden = (|| -> Result<()> {
            let mut cfg = row.config.clone();
            cfg.hidden = true;
            {
                let _g = self.emit_lock.locked();
                self.store.save_bot(&cfg)?;
            }
            // Best effort: a bot with no live actor has nothing to tell.
            let _ = self.send_cmd(id, crate::agent::bot::Cmd::Reconfigure(Box::new(cfg)));
            self.emit_bot(id);
            Ok(())
        })();
        if hidden.is_err() {
            // Not hidden, so a later return must not read as "came back".
            let _ = self.store.kv_delete(&gone_key(id));
        }
        hidden
    }

    fn apply_hq_agent(
        self: &Arc<Self>,
        agent: &HqAgent,
        rows: &[crate::store::BotRow],
        done: &mut Synced,
    ) -> Result<()> {
        // The built-in agent's folder is made when it first runs; its bot is there before that.
        if agent.is_builtin() && !Path::new(&agent.home).is_dir() {
            std::fs::create_dir_all(&agent.home)?;
        }
        // A row without a name would be a native one: never make one.
        if agent.name.trim().is_empty() {
            tracing::warn!("hq agent with no name; no bot");
            return Ok(());
        }
        if !agent.runnable() {
            tracing::debug!(agent = %agent.name, harness = ?agent.harness, "hq agent is not a Claude agent; no bot");
            return Ok(());
        }
        if !Path::new(&agent.home).is_dir() {
            tracing::info!(agent = %agent.name, home = %agent.home, "hq agent folder missing; no bot");
            return Ok(());
        }
        // An invitee's chat with the agent is not the agent's own bot.
        // A bot an agent rename folded into another is never the agent's bot; a deleted one still is (it stays deleted).
        let mine = |b: &&crate::store::BotRow| {
            b.config.merged_into.is_none()
                && b.config.hq_agent.as_deref() == Some(agent.name.as_str())
                && b.config.person.is_none()
        };
        let Some(row) = rows.iter().find(|b| mine(b) && b.is_hq_live()).or_else(|| rows.iter().find(mine)) else {
            let made = self.create_bot(new_bot(agent))?;
            // Born with tasks on: the one-time turn-on is done, so a later "off" from the user stays off.
            if let Some(id) = made["id"].as_str() {
                self.store.kv_set(&tasks_key(id), "1")?;
            }
            done.created.push(agent.name.clone());
            return Ok(());
        };
        // A bot the user deleted stays deleted.
        if row.deleted {
            return Ok(());
        }
        let mut patch = serde_json::Map::new();
        if row.config.description != agent.description {
            patch.insert("description".into(), agent.description.clone().into());
        }
        if row.config.cwd != agent.home {
            patch.insert("cwd".into(), agent.home.clone().into());
        }
        if row.config.builtin != agent.is_builtin() {
            patch.insert("builtin".into(), agent.is_builtin().into());
        }
        // Chats with hq bots auto-thread (a task per burst) like any bot's; older bots were created with it off.
        if self.store.kv_get(&tasks_key(&row.config.id)).is_none() {
            if row.config.tasks == Some(false) {
                patch.insert("tasks".into(), true.into());
            }
            self.store.kv_set(&tasks_key(&row.config.id), "1")?;
        }
        let came_back = row.config.hidden && self.store.kv_get(&gone_key(&row.config.id)).is_some();
        if came_back {
            patch.insert("hidden".into(), false.into());
        }
        if patch.is_empty() {
            return Ok(());
        }
        patch.insert("id".into(), row.config.id.clone().into());
        self.update_bot(&Value::Object(patch))?;
        if came_back {
            self.store.kv_delete(&gone_key(&row.config.id))?;
            done.unhidden.push(agent.name.clone());
        } else {
            done.updated.push(agent.name.clone());
        }
        Ok(())
    }
}

/// An agent's first bot. Permission is Ask: the agent's requests become approval cards until the user says otherwise.
/// Its chat auto-threads: each burst of messages is a task in a thread of its own, as in any bot's chat.
fn new_bot(agent: &HqAgent) -> BotConfig {
    serde_json::from_value(json!({
        "id": "", "name": if agent.is_builtin() { "Quick chats" } else { agent.name.as_str() }, "description": agent.description, "backend": "claude", "cwd": agent.home,
        "hqAgent": agent.name, "permission": "default", "connectors": [], "skills": [], "builtin": agent.is_builtin(),
    }))
    .expect("a valid bot")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::Store;

    fn hub() -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("kith-hq-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "hq-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        (hub, dir)
    }

    fn agent(dir: &Path, name: &str, description: &str) -> HqAgent {
        let home = dir.join(name);
        std::fs::create_dir_all(&home).unwrap();
        HqAgent {
            name: name.into(),
            description: description.into(),
            home: home.to_string_lossy().into_owned(),
            harness: Some(hq::Harness::Claude),
            ..HqAgent::default()
        }
    }

    fn bots(hub: &Hub) -> Vec<BotConfig> {
        hub.store.bots().unwrap().into_iter().filter(|b| !b.deleted).map(|b| b.config).collect()
    }

    #[tokio::test]
    async fn an_agent_gets_one_bot_whose_edits_a_resync_keeps() {
        let (hub, dir) = hub();
        let house = agent(&dir, "house", "keeps the house");
        let done = hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        assert_eq!(done.created, ["house"]);
        let bot = bots(&hub).remove(0);
        assert_eq!(
            (bot.hq_agent.as_deref(), bot.backend.as_str(), bot.cwd.as_str()),
            (Some("house"), "claude", house.home.as_str())
        );
        assert_eq!(bot.permission, crate::store::Permission::Ask, "approval cards until the user says otherwise");
        assert!(bot.model.is_none() && bot.connectors.is_empty() && bot.skills.is_empty());

        hub.update_bot(&json!({"id": bot.id, "name": "Home", "pinned": true, "notify": false, "permission": "auto",
            "hqAgent": "other"}))
            .unwrap();
        // An engine, model, effort or tool change is the CLI's: refused with the command, not dropped. An echo passes.
        for (patch, command) in [
            (json!({"model": "opus"}), "kith house set model"),
            (json!({"backend": "codex"}), "kith house set harness"),
            (json!({"modelOptions": {"effort": "high"}}), "kith house set effort"),
            (json!({"connectors": ["github"]}), "kith house connect"),
            (json!({"skills": ["pdf"]}), "kith house skill add"),
        ] {
            let mut patch = patch;
            patch["id"] = json!(bot.id);
            let e = hub.update_bot(&patch).unwrap_err().to_string();
            assert!(e.contains(command), "{patch}: {e}");
        }
        // An old app's Fast mode switch is no change at all, on or off.
        for fast in [true, false] {
            hub.update_bot(
                &json!({"id": bot.id, "backend": "claude", "model": null, "modelOptions": {}, "fastMode": fast,
                "connectors": [], "skills": []}),
            )
            .unwrap();
        }
        let done = hub.apply_hq_agents(&[agent(&dir, "house", "keeps the house tidy")]).unwrap();
        assert!(done.created.is_empty(), "never a second bot: {done:?}");
        let all = bots(&hub);
        assert_eq!(all.len(), 1);
        let kept = &all[0];
        assert_eq!(
            (kept.name.as_str(), kept.pinned, kept.notify, kept.model.as_deref()),
            ("Home", true, Some(false), None)
        );
        // Model, effort and permission are hq's: an app's edit of them on an hq bot is not stored.
        assert_eq!(kept.permission, crate::store::Permission::Ask);
        assert_eq!((kept.hq_agent.as_deref(), kept.backend.as_str()), (Some("house"), "claude"), "not editable");
        assert_eq!(kept.description, "keeps the house tidy", "hq's description");
    }

    #[tokio::test]
    async fn hq_bots_auto_thread_and_an_older_one_is_turned_on_once() {
        let (hub, dir) = hub();
        let house = agent(&dir, "house", "");
        hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        let bot = bots(&hub).remove(0);
        assert!(bot.uses_tasks(), "a new hq bot starts a task per burst");

        // A new bot is born with the turn-on done: the user's "off" survives the next sync.
        hub.update_bot(&json!({"id": bot.id, "tasks": false})).unwrap();
        hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        assert!(!bots(&hub)[0].uses_tasks());

        // A bot made before tasks were on by default has tasks off; the first sync turns it on, and the user's choice after that stays.
        hub.store.kv_delete(&tasks_key(&bot.id)).unwrap();
        hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        assert!(bots(&hub)[0].uses_tasks());
        hub.update_bot(&json!({"id": bot.id, "tasks": false})).unwrap();
        hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        assert!(!bots(&hub)[0].uses_tasks());
    }

    #[tokio::test]
    async fn a_gone_agent_is_hidden_and_comes_back_but_a_users_hide_stays() {
        let (hub, dir) = hub();
        let (house, money) = (agent(&dir, "house", ""), agent(&dir, "money", ""));
        hub.apply_hq_agents(&[house.clone(), money.clone()]).unwrap();
        let id = |name: &str| bots(&hub).into_iter().find(|b| b.name == name).unwrap().id;
        hub.update_bot(&json!({"id": id("money"), "hidden": true})).unwrap();

        let done = hub.apply_hq_agents(&[]).unwrap();
        assert_eq!(done.hidden, ["house"], "money was hidden already");
        assert!(bots(&hub).iter().all(|b| b.hidden), "hidden, not deleted");

        let done = hub.apply_hq_agents(&[house, money]).unwrap();
        assert_eq!(done.unhidden, ["house"]);
        let hidden: Vec<_> = bots(&hub).into_iter().filter(|b| b.hidden).map(|b| b.name).collect();
        assert_eq!(hidden, ["money"], "the user's own hide is theirs");
    }

    #[tokio::test]
    async fn only_agents_the_host_can_start_get_bots() {
        // What `hq ls --json` prints: an agent from an older hq has no harness, which means Claude; Codex and the engines of
        // the table with an ACP mode run (dsh has none); one this version
        // doesn't know is never started.
        let listed: Vec<HqAgent> = serde_json::from_str(
            r#"[{"name":"a","description":"","home":"/x"},{"name":"b","description":"","home":"/x","harness":"claude"},
               {"name":"c","description":"","home":"/x","harness":"codex"},{"name":"d","description":"","home":"/x","harness":"frobnicator"}]"#,
        )
        .unwrap();
        assert_eq!(listed.iter().map(HqAgent::runnable).collect::<Vec<_>>(), [true, true, true, false]);

        let (hub, dir) = hub();
        let mut codex = agent(&dir, "coder", "");
        codex.harness = Some(hq::Harness::Dsh);
        let house = agent(&dir, "house", "");
        let done = hub.apply_hq_agents(&[codex.clone(), house.clone()]).unwrap();
        assert_eq!(done.created, ["house"], "no bot that would fail on every message");
        // An agent that switches to another harness is taken off the roster like one that left hq.
        let mut moved = house;
        moved.harness = Some(hq::Harness::Dsh);
        let done = hub.apply_hq_agents(&[codex, moved]).unwrap();
        assert_eq!(done.hidden, ["house"]);
    }

    #[tokio::test]
    async fn a_deleted_bot_and_a_missing_folder_make_no_bot() {
        let (hub, dir) = hub();
        let house = agent(&dir, "house", "");
        hub.apply_hq_agents(std::slice::from_ref(&house)).unwrap();
        hub.delete_bot(&bots(&hub)[0].id).unwrap();
        let ghost = HqAgent {
            name: "ghost".into(),
            description: String::new(),
            home: "/no/such/folder".into(),
            ..HqAgent::default()
        };
        let done = hub.apply_hq_agents(&[house, ghost]).unwrap();
        assert_eq!(done, Synced::default());
        assert!(bots(&hub).is_empty());
    }

    #[tokio::test]
    async fn a_renamed_agent_whose_folder_is_gone_is_hidden_and_the_sync_goes_on() {
        let (hub, dir) = hub();
        let old = agent(&dir, "ask-kai", "");
        hub.apply_hq_agents(std::slice::from_ref(&old)).unwrap();
        // An invitee's chat with the same agent.
        let mut person = bots(&hub).remove(0);
        person.id = "person-bot".into();
        person.person = Some("tommy".into());
        hub.store.save_bot(&person).unwrap();

        std::fs::remove_dir_all(&old.home).unwrap();
        let new = agent(&dir, "whos-kai", "");
        let done = hub.apply_hq_agents(std::slice::from_ref(&new)).unwrap();
        assert_eq!(done.created, ["whos-kai"]);
        assert_eq!(done.hidden, ["ask-kai", "ask-kai"], "the owner's bot and the person's");
        assert_eq!(done.failed, Vec::<String>::new());
        let hidden: Vec<_> = bots(&hub).into_iter().filter(|b| b.hidden).collect();
        assert_eq!(hidden.len(), 2);
        assert!(hidden.iter().all(|b| hub.store.kv_get(&gone_key(&b.id)).is_some()));
        // Nothing left to hide: the next sync is quiet.
        assert_eq!(hub.apply_hq_agents(std::slice::from_ref(&new)).unwrap(), Synced::default());
    }

    #[tokio::test]
    async fn one_agent_failing_does_not_stop_the_others() {
        let (hub, dir) = hub();
        let (bad, good) = (agent(&dir, "bad", "old"), agent(&dir, "good", "old"));
        hub.apply_hq_agents(&[bad.clone(), good.clone()]).unwrap();
        // A stored row no edit can pass (`validate` refuses its project id).
        let mut row = bots(&hub).into_iter().find(|b| b.name == "bad").unwrap();
        row.project = Some("Not A Project".into());
        hub.store.save_bot(&row).unwrap();

        let fresh = agent(&dir, "fresh", "");
        let (mut bad, mut good) = (bad, good);
        bad.description = "new".into();
        good.description = "new".into();
        let done = hub.apply_hq_agents(&[bad, good, fresh]).unwrap();
        assert_eq!(done.failed, ["bad"]);
        assert_eq!(done.updated, ["good"]);
        assert_eq!(done.created, ["fresh"]);
    }
}
