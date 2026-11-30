//! The agents the owner brought into a person chat (`pc_agents`) and the runs their @'s started (`pc_agent_runs`).
//! Schema 23. A row says the agent is in that chat at a level; `applied` is the level kith-auth was last told, so a level
//! changed while a run is going is written to kith-auth by the next run, not under the running one. The rows stay when a
//! contact ends (an undo gives the levels back); only the owner's remove deletes one.
//!
//! A run row is the one thing that ties an agent's reply to the message that asked for it: `(msg_id, agent)` is claimed
//! once (a resend of the same message claims nothing), the host turn that answers it is recorded as `(chat_id, turn)`, and
//! only that turn's final text is posted to the person chat.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

pub const ASK: &str = "ask";
pub const WORK: &str = "work";

/// An agent in one person chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcAgent {
    pub contact_id: String,
    pub agent: String,
    /// `ask` or `work`.
    pub level: String,
    /// The level kith-auth holds for the chat's principal, None before the first run.
    pub applied: Option<String>,
    pub joined_at: i64,
}

/// A run an @ started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcRun {
    pub msg_id: String,
    pub agent: String,
    pub contact_id: String,
    /// The contact epoch of the message that asked: the reply is sent under it, so a chat that moved on takes nothing.
    pub epoch: i64,
    /// The agent's chat row, and the turn its run is. None until the entry is written.
    pub chat_id: Option<String>,
    pub turn: Option<i64>,
    /// `running`, `done` or `failed`.
    pub state: String,
}

fn row_agent(r: &rusqlite::Row) -> rusqlite::Result<PcAgent> {
    Ok(PcAgent { contact_id: r.get(0)?, agent: r.get(1)?, level: r.get(2)?, applied: r.get(3)?, joined_at: r.get(4)? })
}

const AGENT_COLS: &str = "contact_id, agent, level, applied, joined_at";
const RUN_COLS: &str = "msg_id, agent, contact_id, epoch, chat_id, turn, state";

fn row_run(r: &rusqlite::Row) -> rusqlite::Result<PcRun> {
    Ok(PcRun {
        msg_id: r.get(0)?,
        agent: r.get(1)?,
        contact_id: r.get(2)?,
        epoch: r.get(3)?,
        chat_id: r.get(4)?,
        turn: r.get(5)?,
        state: r.get(6)?,
    })
}

impl Store {
    pub fn pc_agent(&self, contact_id: &str, agent: &str) -> Result<Option<PcAgent>> {
        let c = self.db.locked();
        Ok(c.query_row(
            &format!("SELECT {AGENT_COLS} FROM pc_agents WHERE contact_id = ?1 AND agent = ?2"),
            params![contact_id, agent],
            row_agent,
        )
        .optional()?)
    }

    /// The agents in one chat, in the order they joined.
    pub fn pc_agents_of(&self, contact_id: &str) -> Result<Vec<PcAgent>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {AGENT_COLS} FROM pc_agents WHERE contact_id = ?1 ORDER BY joined_at, agent"))?;
        Ok(st.query_map([contact_id], row_agent)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Every contact that has an agent in its chat.
    pub fn pc_agent_contacts(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("SELECT DISTINCT contact_id FROM pc_agents ORDER BY contact_id")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Brings an agent in at `level`. Returns whether it was new here: false leaves the row (and its level) as it was.
    pub fn pc_agent_join(&self, contact_id: &str, agent: &str, level: &str, at: i64) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "INSERT OR IGNORE INTO pc_agents(contact_id, agent, level, applied, joined_at) VALUES(?1, ?2, ?3, NULL, ?4)",
            params![contact_id, agent, level, at],
        )?;
        Ok(n == 1)
    }

    pub fn pc_agent_set_level(&self, contact_id: &str, agent: &str, level: &str) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "UPDATE pc_agents SET level = ?3 WHERE contact_id = ?1 AND agent = ?2",
            params![contact_id, agent, level],
        )?;
        Ok(n == 1)
    }

    /// Notes the level kith-auth now holds (None: it holds none, the membership was taken away).
    pub fn pc_agent_applied(&self, contact_id: &str, agent: &str, applied: Option<&str>) -> Result<()> {
        self.db.locked().execute(
            "UPDATE pc_agents SET applied = ?3 WHERE contact_id = ?1 AND agent = ?2",
            params![contact_id, agent, applied],
        )?;
        Ok(())
    }

    /// The owner's remove: the agent is out of the chat, and its runs there are over.
    pub fn pc_agent_remove(&self, contact_id: &str, agent: &str) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let n = tx.execute("DELETE FROM pc_agents WHERE contact_id = ?1 AND agent = ?2", params![contact_id, agent])?;
        tx.execute(
            "UPDATE pc_agent_runs SET state = 'failed' WHERE contact_id = ?1 AND agent = ?2 AND state = 'running'",
            params![contact_id, agent],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Claims the run of `agent` for the message `msg_id`: true once, false for every repeat.
    pub fn pc_run_claim(&self, msg_id: &str, agent: &str, contact_id: &str, epoch: i64) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "INSERT OR IGNORE INTO pc_agent_runs(msg_id, agent, contact_id, epoch, state)
             VALUES(?1, ?2, ?3, ?4, 'running')",
            params![msg_id, agent, contact_id, epoch],
        )?;
        Ok(n == 1)
    }

    /// The run is the host turn `turn` of the agent's chat `chat_id`.
    pub fn pc_run_started(&self, msg_id: &str, agent: &str, chat_id: &str, turn: i64) -> Result<()> {
        self.db.locked().execute(
            "UPDATE pc_agent_runs SET chat_id = ?3, turn = ?4 WHERE msg_id = ?1 AND agent = ?2",
            params![msg_id, agent, chat_id, turn],
        )?;
        Ok(())
    }

    /// The running run that is turn `turn` of chat `chat_id`.
    pub fn pc_run_of_turn(&self, chat_id: &str, turn: i64) -> Option<PcRun> {
        let c = self.db.locked();
        c.query_row(
            &format!("SELECT {RUN_COLS} FROM pc_agent_runs WHERE chat_id = ?1 AND turn = ?2 AND state = 'running'"),
            params![chat_id, turn],
            row_run,
        )
        .optional()
        .ok()
        .flatten()
    }

    /// Closes a run: `done` (its reply was posted) or `failed`. Only a running one closes, so a second call is a no-op;
    /// returns whether this call closed it.
    pub fn pc_run_end(&self, msg_id: &str, agent: &str, state: &str) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "UPDATE pc_agent_runs SET state = ?3 WHERE msg_id = ?1 AND agent = ?2 AND state = 'running'",
            params![msg_id, agent, state],
        )?;
        Ok(n == 1)
    }

    /// The runs of one contact still going.
    pub fn pc_runs_running(&self, contact_id: &str) -> Result<Vec<PcRun>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {RUN_COLS} FROM pc_agent_runs WHERE contact_id = ?1 AND state = 'running'"))?;
        Ok(st.query_map([contact_id], row_run)?.collect::<rusqlite::Result<_>>()?)
    }

    #[cfg(test)]
    pub fn pc_run(&self, msg_id: &str, agent: &str) -> Option<PcRun> {
        let c = self.db.locked();
        c.query_row(
            &format!("SELECT {RUN_COLS} FROM pc_agent_runs WHERE msg_id = ?1 AND agent = ?2"),
            params![msg_id, agent],
            row_run,
        )
        .optional()
        .ok()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;

    #[test]
    fn a_run_is_claimed_once_and_closes_once() {
        let s = temp_store();
        assert!(s.pc_run_claim("pm_1", "architect", "ct", 2).unwrap());
        assert!(!s.pc_run_claim("pm_1", "architect", "ct", 2).unwrap(), "a repeat claims nothing");
        assert!(s.pc_run_claim("pm_1", "coder", "ct", 2).unwrap(), "another agent of the same message is its own run");
        s.pc_run_started("pm_1", "architect", "chat1", 4).unwrap();
        assert_eq!(s.pc_run_of_turn("chat1", 4).map(|r| r.msg_id), Some("pm_1".into()));
        assert!(s.pc_run_of_turn("chat1", 5).is_none(), "another turn of the chat is not this run");
        assert!(s.pc_run_end("pm_1", "architect", "done").unwrap());
        assert!(!s.pc_run_end("pm_1", "architect", "done").unwrap());
        assert!(s.pc_run_of_turn("chat1", 4).is_none(), "a finished run answers nothing more");
    }

    #[test]
    fn an_agent_joins_once_keeps_its_level_and_a_remove_ends_its_runs() {
        let s = temp_store();
        assert!(s.pc_agent_join("ct", "architect", ASK, 10).unwrap());
        assert!(!s.pc_agent_join("ct", "architect", WORK, 11).unwrap());
        assert_eq!(s.pc_agent("ct", "architect").unwrap().unwrap().level, ASK);
        assert!(s.pc_agent_set_level("ct", "architect", WORK).unwrap());
        assert!(!s.pc_agent_set_level("ct", "coder", WORK).unwrap(), "no row, no level");
        s.pc_run_claim("pm_1", "architect", "ct", 2).unwrap();
        assert!(s.pc_agent_remove("ct", "architect").unwrap());
        assert!(s.pc_agent("ct", "architect").unwrap().is_none());
        assert_eq!(s.pc_run("pm_1", "architect").unwrap().state, "failed");
        assert!(s.pc_agent_join("ct", "architect", ASK, 12).unwrap(), "a later @ is a new join");
    }
}
