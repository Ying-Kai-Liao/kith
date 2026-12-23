//! A chat never quietly runs with more access than its agent has now. Once a Claude or unboxed Codex session exists the
//! host asks it into the agent's permission mode, then judges the mode it is in (`engines::mode_no_wider`):
//!
//! - no wider than asked: it goes on, whether or not the ask was taken;
//! - a loaded session that is wider, or whose mode can't be told: it is dropped and one new session is made, which is
//!   told the latest messages with its first prompt;
//! - a new session that is still wider: [`Actor::still_wider`].
//!
//! Other runs never get here: a boxed Codex one starts in its profile or not at all, Hermes starts only in bypass, and
//! Kith knows no modes of the other engines, so it asks them for none.

use super::{Actor, NoticeStyle, session_owner};
use crate::agent::acp::{self, FailureKind};
use crate::agent::hq;
use crate::store::lane_key;
use anyhow::{Result, bail};
use kith_kernel::engines;
use serde_json::Value;

/// A mode the session is in that allows more than the one the agent asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wider {
    /// The engine's id for the agent's mode.
    asked: &'static str,
    /// What the session reports; `None`: nothing.
    now: Option<String>,
}

impl Wider {
    fn now(&self) -> &str {
        self.now.as_deref().unwrap_or("a mode it doesn't report")
    }

    /// Why a start was stopped. Shown to whoever was chatting, so it names the two modes and nothing else.
    pub(super) fn refusal(&self) -> String {
        format!(
            "This agent is set to the permission mode {}, but the engine would run this chat in {}, which allows more, \
             so it was not started. The agent's owner can change its mode or engine.",
            self.asked,
            self.now()
        )
    }
}

impl std::fmt::Display for Wider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.refusal())
    }
}

impl std::error::Error for Wider {}

/// Whether the mode `now` allows more than `launch`'s permission mode. `None` too for a run whose mode is not judged.
pub(super) fn wider(launch: &hq::Launch, now: Option<&str>) -> Option<Wider> {
    if launch.codex_box().is_some() {
        return None;
    }
    let permission = launch.permission_mode?.as_str();
    let (engine, asked) = if launch.is_codex() {
        ("codex", engines::session_modes("codex", super::hq::codex_reach(permission)?))
    } else if launch.other_engine().is_none() {
        ("claude", std::slice::from_ref(&permission))
    } else {
        return None;
    };
    // Either adapter's id of the asked mode will do.
    if asked.iter().any(|asked| engines::mode_no_wider(engine, now, asked)) {
        return None;
    }
    Some(Wider { asked: asked.first().copied()?, now: now.map(str::to_owned) })
}

/// The environment that starts an unboxed Codex adapter in the agent's mode. It wins over the mode a loaded session
/// ended in, so that conversation is kept. The Zed adapter ignores it; `session/set_mode` is sent all the same.
pub(super) fn initial_mode_env(launch: &hq::Launch) -> Option<(String, String)> {
    if !launch.is_codex() || launch.codex_box().is_some() {
        return None;
    }
    let reach = super::hq::codex_reach(launch.permission_mode?.as_str())?;
    let mode = engines::session_modes("codex", reach).first()?;
    Some(("INITIAL_AGENT_MODE".to_owned(), (*mode).to_owned()))
}

impl Actor {
    /// Asks session `sid`, which `session/new` or `session/load` answered `res` for, into `launch`'s mode. Returns the
    /// mode it is in as far as the host can tell. An error ends the start and the process with it.
    pub(super) async fn hold_mode(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<Option<String>> {
        let done = self.ask_mode(sid, res, launch).await;
        if done.is_err()
            && let Some(conn) = self.conn.take()
        {
            conn.acp.kill().await;
        }
        done
    }

    async fn ask_mode(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<Option<String>> {
        let permission = launch.permission_mode.map(hq::PermissionMode::as_str);
        if launch.codex_box().is_some() {
            self.set_codex_box_mode(sid, res, launch.run_network).await?;
        } else if launch.is_codex() {
            return self.set_codex_mode(sid, res, permission).await;
        } else if launch.other_engine().is_none() {
            return self.set_claude_mode(sid, res, permission).await;
        } else if let Some(engine) = launch.other_engine().filter(|e| engines::refuses_unbypassed(e)) {
            self.set_unbypassed_engine_mode(engine, sid, res).await?;
        }
        if self.conn.is_none() {
            return Err(acp::Failure::error(FailureKind::Timeout, "the agent didn't answer session/set_mode"));
        }
        Ok(None)
    }

    /// [`Self::hold_mode`] for a session just made: there is no older one to go back to, so a mode that is still wider
    /// goes to [`Self::still_wider`].
    pub(super) async fn hold_new_mode(
        &mut self,
        sid: &str,
        res: &Value,
        launch: &hq::Launch,
    ) -> Result<Option<String>> {
        let now = self.hold_mode(sid, res, launch).await?;
        if let Some(wider) = wider(launch, now.as_deref())
            && let Err(stopped) = self.still_wider(&wider)
        {
            // Never prompted, and not left in the process to be woken in that mode.
            if let Some(conn) = self.conn.take() {
                conn.acp.kill().await;
            }
            return Err(stopped);
        }
        Ok(now)
    }

    /// A new session that is still wider than the agent's mode: a guest's chat does not start; the owner's goes on and
    /// is told. The owner's half is a default that waits for Kai: without the `person` condition it stops too.
    fn still_wider(&mut self, wider: &Wider) -> Result<()> {
        if self.cfg.person.is_some() {
            bail!(wider.clone());
        }
        let (name, asked, now) = (&self.cfg.name, wider.asked, wider.now());
        let text = format!(
            "{name} is set to the permission mode {asked}, but this chat runs in {now}, which allows more. It goes on. \
             To hold it to {asked}, choose a mode this engine offers for {name}, or move {name} to another engine."
        );
        self.notice(&text, NoticeStyle::Divider);
        Ok(())
    }

    /// Drops the loaded session `sid` of `slot` for being wider than the agent's mode. It is closed, or the process is
    /// stopped when the engine can't close it: left loaded, the engine can still wake on it in that mode. The stored id
    /// goes where `hq_set_session` put it, so a backup's leaves the agent's own alone.
    pub(super) async fn leave_wider_session(&mut self, slot: Option<&str>, sid: &str, wider: &Wider) {
        tracing::info!(bot = %self.cfg.id, session = sid, asked = wider.asked, now = wider.now(), "session is wider than the agent's mode");
        if self.conn.as_ref().is_some_and(|c| c.sessions.close) {
            self.close_session(sid).await;
        }
        if self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(sid))
            && let Some(conn) = self.conn.take()
        {
            conn.acp.kill().await;
        }
        match self.serving.clone() {
            None => drop(self.forget_session_in(slot)),
            Some(entry) => {
                self.backup_sessions.remove(&(entry, slot.unwrap_or_default().to_owned()));
                // As `forget_session_in`: what the core binds to it moves onto the next one.
                self.writer.renewed |= slot == self.slot(&self.home).as_deref();
            }
        }
        self.set_moved_off(slot, "*");
        let (name, asked, now) = (&self.cfg.name, wider.asked, wider.now());
        let text = format!(
            "This chat's session ran in {now}, which allows more than {name} has now ({asked}), so it goes on in a new \
             session."
        );
        self.notice(&text, NoticeStyle::Divider);
    }

    /// Where it is kept that `slot`'s chat was moved off a wider session and the new one has not been prompted: `*`
    /// until there is one, then its id. In the store, so it outlives a parked start, a retired actor and a restart.
    fn moved_off_key(&self, slot: Option<&str>) -> String {
        lane_key("moved-off", &session_owner(&self.cfg), &self.lane_of(slot))
    }

    fn moved_off(&self, slot: Option<&str>) -> Option<String> {
        self.hub.store.kv_get(&self.moved_off_key(slot)).filter(|s| !s.is_empty())
    }

    fn set_moved_off(&self, slot: Option<&str>, value: &str) {
        if let Err(error) = self.hub.store.kv_set(&self.moved_off_key(slot), value) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't store the moved session");
        }
    }

    /// The chat starts over (New session, another folder): nothing of the old one is told to what comes next.
    pub(super) fn forget_moved_off(&self, slot: Option<&str>) {
        if self.moved_off(slot).is_some() {
            self.set_moved_off(slot, "");
        }
    }

    /// Whether the session `sid`, just made for `slot`, takes the place of a wider one.
    pub(super) fn succeeds_wider(&self, slot: Option<&str>, sid: Option<&str>) -> bool {
        let Some(sid) = sid.filter(|_| self.moved_off(slot).is_some()) else { return false };
        self.set_moved_off(slot, sid);
        true
    }

    /// The latest messages, for the first prompt of a session that took a wider one's place. None in a room: the
    /// preface does not follow the room's reading rules.
    pub(super) fn moved_off_preface(&self) -> Option<String> {
        let slot = self.slot(&self.lane);
        if self.moved_off(slot.as_deref()) != self.turn_session || self.turn_session.is_none() {
            return None;
        }
        let room = self.active_group.is_some()
            || self.hub.store.bot(&self.lane.chat).ok().flatten().is_none_or(|r| r.config.is_group());
        if room { None } else { self.narrowed_preface() }
    }

    /// `sid` was prompted: it has been told.
    pub(super) fn moved_off_told(&self, slot: Option<&str>, sid: &str) {
        if self.moved_off(slot).as_deref() == Some(sid) {
            self.set_moved_off(slot, "");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn launch(harness: &str, mode: &str) -> hq::Launch {
        hq::printed_launch(json!({"harness": harness, "permission_mode": mode}))
    }

    #[test]
    fn only_a_claude_or_unboxed_codex_run_is_judged() {
        assert_eq!(wider(&launch("claude", "auto"), Some("acceptEdits")), None);
        let over = wider(&launch("claude", "default"), Some("bypassPermissions")).unwrap();
        assert!(over.refusal().contains("default") && over.refusal().contains("bypassPermissions"), "{over}");
        assert!(wider(&launch("claude", "default"), None).is_some());
        // Either adapter's id of the asked mode.
        assert_eq!(wider(&launch("codex", "acceptEdits"), Some("auto")), None);
        assert_eq!(wider(&launch("codex", "acceptEdits"), Some("workspace-write")), None);
        assert!(wider(&launch("codex", "acceptEdits"), Some("agent")).is_some());
        assert_eq!(wider(&launch("codex", "bypassPermissions"), None), None);
        let other = hq::printed_launch(json!({"harness": "claude", "engine": "hermes", "permission_mode": "default"}));
        assert_eq!(wider(&other, None), None);
    }

    #[test]
    fn codex_starts_in_the_agents_mode_and_nothing_else_does() {
        let env = |harness, mode| initial_mode_env(&launch(harness, mode)).map(|(_, v)| v);
        assert_eq!(env("codex", "default").as_deref(), Some("read-only"));
        assert_eq!(env("codex", "auto").as_deref(), Some("workspace-write"));
        assert_eq!(env("codex", "bypassPermissions").as_deref(), Some("agent-full-access"));
        assert_eq!(env("claude", "default"), None);
    }
}
