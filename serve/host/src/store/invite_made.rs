//! What each invite made (`invite_made`): the grants the person did not have before it and whether it made the person.
//! Cancelling an unused invite, or its expiring unused, takes that back (`api::invite_undo`). The claim on an agent
//! ends when the owner changes that agent for the person, not when they send it unchanged. A row goes once it is taken
//! back or handed to another invite, or when it claims no agent and did not make the person.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeMap;

/// What one invite made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteMade {
    pub invite_id: String,
    pub person_id: String,
    pub made_person: bool,
    /// `{agent: role}`, only the agents the person did not have.
    pub agents: BTreeMap<String, String>,
    pub created_at: i64,
}

impl Store {
    pub fn put_invite_made(&self, m: &InviteMade) -> Result<()> {
        self.db.locked().execute(
            "INSERT OR REPLACE INTO invite_made(invite_id, person_id, made_person, agents, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![m.invite_id, m.person_id, m.made_person, serde_json::to_string(&m.agents)?, m.created_at],
        )?;
        Ok(())
    }

    pub fn invite_made(&self, id: &str) -> Result<Option<InviteMade>> {
        let c = self.db.locked();
        let row = c.query_row(
            "SELECT invite_id, person_id, made_person, agents, created_at FROM invite_made WHERE invite_id = ?1",
            [id],
            |r| {
                Ok(InviteMade {
                    invite_id: r.get(0)?,
                    person_id: r.get(1)?,
                    made_person: r.get(2)?,
                    agents: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    created_at: r.get(4)?,
                })
            },
        );
        Ok(row.optional()?)
    }

    pub fn delete_invite_made(&self, id: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM invite_made WHERE invite_id = ?1", [id])?;
        Ok(())
    }

    /// The cancelled invites whose take-back has not finished (the host stopped in the middle, or something refused).
    pub fn unfinished_cancels(&self) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT m.invite_id FROM invite_made m JOIN invites i ON i.invite_id = m.invite_id
             WHERE i.revoked_at IS NOT NULL AND i.used_at IS NULL",
        )?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The invites that ran out before `before` unused, not cancelled, and still with something to take back.
    pub fn expired_unused(&self, before: i64) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT m.invite_id FROM invite_made m JOIN invites i ON i.invite_id = m.invite_id
             WHERE i.revoked_at IS NULL AND i.used_at IS NULL AND i.expires_at < ?1",
        )?;
        Ok(st.query_map([before], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Ends the claim on these agents (`None`: all of them) of the person under `ids`, which the owner changed or
    /// shared themselves: no invite takes one back.
    pub fn end_invite_claims(&self, ids: &[String], agents: Option<&[&str]>) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let rows: Vec<(String, bool, String)> = tx
            .prepare(
                "SELECT invite_id, made_person, agents FROM invite_made
                 WHERE person_id IN (SELECT value FROM json_each(?1))",
            )?
            .query_map([serde_json::to_string(ids)?], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (invite, made_person, raw) in rows {
            let mut left: BTreeMap<String, String> = serde_json::from_str(&raw).unwrap_or_default();
            left.retain(|a, _| agents.is_some_and(|set| !set.contains(&a.as_str())));
            if left.is_empty() && !made_person {
                tx.execute("DELETE FROM invite_made WHERE invite_id = ?1", [&invite])?;
            } else {
                tx.execute(
                    "UPDATE invite_made SET agents = ?2 WHERE invite_id = ?1",
                    params![invite, serde_json::to_string(&left)?],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether a person under `ids` has ever joined: a membership (kept aside by a revoke too) or a used invite.
    pub fn has_joined(&self, ids: &[String]) -> Result<bool> {
        let sql = "SELECT EXISTS(
            SELECT 1 FROM memberships WHERE person_id IN (SELECT value FROM json_each(?1))
            UNION ALL SELECT 1 FROM suspended_memberships WHERE person_id IN (SELECT value FROM json_each(?1))
            UNION ALL SELECT 1 FROM invites WHERE used_at IS NOT NULL AND person_id IN (SELECT value FROM json_each(?1))
            UNION ALL SELECT 1 FROM suspended_invites
                WHERE used_at IS NOT NULL AND person_id IN (SELECT value FROM json_each(?1)))";
        Ok(self.db.locked().query_row(sql, [serde_json::to_string(ids)?], |r| r.get(0))?)
    }
}
