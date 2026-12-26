//! Roles in a group room (designs/2026-12-23-group-routines): a named role and the member agent that holds it. One holder
//! per role, an agent may hold several. The row's `id` is the trimmed, lowercased name, so names are unique whatever their
//! case; `name` keeps the owner's spelling. A role with no holder has no row. The room's lead is not here: it stays
//! `config.lead` and reads as the reserved role `lead` (`team::roles`).
//!
//! Rows leave with their holder in the same write that takes the holder out: `save_bot` drops the roles of an agent a room's
//! new member list no longer has, `delete_bot` drops an agent's roles everywhere and a room's own, `drop_room` the room's.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;

/// One role of a room and the bot that holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomRole {
    pub id: String,
    pub name: String,
    /// The member agent's bot id.
    pub holder: String,
}

impl Store {
    /// The roles of `room`, oldest first.
    pub fn room_roles(&self, room: &str) -> Vec<RoomRole> {
        let c = self.db.locked();
        let Ok(mut st) = c.prepare("SELECT id, name, holder FROM room_roles WHERE room = ?1 ORDER BY rowid") else {
            return vec![];
        };
        st.query_map([room], |r| Ok(RoomRole { id: r.get(0)?, name: r.get(1)?, holder: r.get(2)? }))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Gives role `id` of `room` to `holder`, replacing its holder and spelling; the role keeps its place in the list.
    pub fn put_room_role(&self, room: &str, id: &str, name: &str, holder: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT INTO room_roles(room, id, name, holder) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(room, id) DO UPDATE SET name = ?3, holder = ?4",
            params![room, id, name, holder],
        )?;
        Ok(())
    }

    /// The role has no holder any more. True when it had one.
    pub fn clear_room_role(&self, room: &str, id: &str) -> Result<bool> {
        let c = self.db.locked();
        Ok(c.execute("DELETE FROM room_roles WHERE room = ?1 AND id = ?2", params![room, id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_has_one_holder_and_clearing_it_removes_the_row() {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        assert_eq!(s.room_roles("r"), vec![]);
        s.put_room_role("r", "writer", "Writer", "a").unwrap();
        s.put_room_role("r", "editor", "Editor", "a").unwrap();
        s.put_room_role("r", "writer", "WRITER", "b").unwrap();
        let roles = s.room_roles("r");
        assert_eq!(
            roles.iter().map(|r| (r.id.as_str(), r.name.as_str(), r.holder.as_str())).collect::<Vec<_>>(),
            [("writer", "WRITER", "b"), ("editor", "Editor", "a")],
            "the holder and the spelling follow the last write; the place stays"
        );
        assert!(s.clear_room_role("r", "writer").unwrap());
        assert!(!s.clear_room_role("r", "writer").unwrap());
        assert_eq!(s.room_roles("other"), vec![]);
    }
}
