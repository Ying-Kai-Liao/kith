//! Members who left (designs/2026-12-07-leave): what this Mac keeps of a membership its person ended themselves, after the
//! pull has forgotten the person whole. The row is the proof the step ran (a second pull inserts nothing and forgets
//! nothing), the source of the sharer's Feed line, and of the "left on" reading of a contact that has no person any more.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// One `people_left` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeopleLeft {
    pub membership_id: String,
    pub user_id: String,
    /// The person's name as the sharer knew them, never an email.
    pub name: String,
    /// The agents they held, in the order the Feed line shows them.
    pub agents: Vec<LeftAgent>,
    /// When the cloud says they left (ms).
    pub left_at: i64,
    /// Whether the Feed line was written (or none was to be).
    pub noticed: bool,
}

/// An agent a leaver held: its id (to find the sharer's chat with it) and the name shown.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LeftAgent {
    pub agent: String,
    pub name: String,
}

const COLS: &str = "membership_id, user_id, name, agents_json, left_at, noticed";

fn row(r: &rusqlite::Row) -> rusqlite::Result<PeopleLeft> {
    let agents: String = r.get(3)?;
    Ok(PeopleLeft {
        membership_id: r.get(0)?,
        user_id: r.get(1)?,
        name: r.get(2)?,
        agents: serde_json::from_str(&agents).unwrap_or_default(),
        left_at: r.get(4)?,
        noticed: r.get::<_, i64>(5)? != 0,
    })
}

impl Store {
    /// The person a left membership was: the invite this Mac made for it (the model's `invs`), live or set aside, else the
    /// membership row by id. None once they were forgotten already.
    pub fn person_of_left(&self, membership_id: &str, invite_id: &str) -> Result<Option<String>> {
        let c = self.db.locked();
        for (sql, key) in [
            ("SELECT person_id FROM invites WHERE invite_id = ?1", invite_id),
            ("SELECT person_id FROM suspended_invites WHERE invite_id = ?1", invite_id),
            ("SELECT person_id FROM memberships WHERE membership_id = ?1", membership_id),
            ("SELECT person_id FROM suspended_memberships WHERE membership_id = ?1", membership_id),
        ] {
            if let Some(person) = c.query_row(sql, [key], |r| r.get::<_, String>(0)).optional()? {
                return Ok(Some(person));
            }
        }
        Ok(None)
    }

    /// Whether `person` still holds a membership here under another id than `membership_id`: a later share's, which a
    /// late copy of an older leave must not end. A paused one (set aside in `suspended_memberships`) counts: the pause cut
    /// it, the person did not leave it. An owner's revoke deletes its row, so every row here is live or paused.
    pub fn has_other_membership(&self, person: &str, membership_id: &str) -> Result<bool> {
        Ok(self.db.locked().query_row(
            "SELECT EXISTS(SELECT 1 FROM memberships WHERE person_id = ?1 AND membership_id <> ?2)
                 OR EXISTS(SELECT 1 FROM suspended_memberships WHERE person_id = ?1 AND membership_id <> ?2)",
            params![person, membership_id],
            |r| r.get(0),
        )?)
    }

    /// Keeps a left membership; true when it was new. A repeat changes nothing.
    pub fn put_people_left(&self, l: &PeopleLeft) -> Result<bool> {
        let n = self.db.locked().execute(
            &format!(
                "INSERT INTO people_left({COLS}) VALUES(?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(membership_id) DO NOTHING"
            ),
            params![
                l.membership_id,
                l.user_id,
                l.name,
                serde_json::to_string(&l.agents)?,
                l.left_at,
                i64::from(l.noticed)
            ],
        )?;
        Ok(n > 0)
    }

    pub fn people_left_has(&self, membership_id: &str) -> Result<bool> {
        Ok(self.db.locked().query_row(
            "SELECT EXISTS(SELECT 1 FROM people_left WHERE membership_id = ?1)",
            [membership_id],
            |r| r.get(0),
        )?)
    }

    /// The left memberships whose Feed line is not written yet, oldest first.
    pub fn people_left_unnoticed(&self) -> Result<Vec<PeopleLeft>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {COLS} FROM people_left WHERE noticed = 0 ORDER BY left_at, membership_id"))?;
        Ok(st.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn mark_left_noticed(&self, membership_id: &str) -> Result<()> {
        self.db.locked().execute("UPDATE people_left SET noticed = 1 WHERE membership_id = ?1", [membership_id])?;
        Ok(())
    }

    /// The newest membership of account `user_id` that ended by their own leave.
    pub fn left_of_user(&self, user_id: &str) -> Option<PeopleLeft> {
        let c = self.db.locked();
        let found = c
            .query_row(
                &format!(
                    "SELECT {COLS} FROM people_left WHERE user_id = ?1 ORDER BY left_at DESC, membership_id DESC LIMIT 1"
                ),
                [user_id],
                row,
            )
            .optional();
        super::logged("left of user", found).flatten()
    }
}
