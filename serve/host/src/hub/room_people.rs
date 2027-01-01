//! A person's join or leave in a group room, written and told in one step (rooms with people).

use super::Hub;
use crate::LockExt;
use crate::chat::group::membership_lock;
use crate::chat::room_people::{Seat, room_agents};
use crate::remote::core_revokes::Held;
use crate::store::{Entry, Lane};
use anyhow::Result;
use serde_json::{Value, json};

impl Hub {
    /// The person `held` joins (`join`) or leaves `room`: the `personJoined` / `personLeft` line and the stay's row land
    /// in one store transaction, then the line is sent like any entry. `None` when nothing changed (already in under any
    /// of their ids, or not in under any). A join writes the stay under their first id; a leave ends it under every id.
    ///
    /// The caller holds `chat::group::membership_lock`, so this is the lock order every room edit uses (membership,
    /// then emit).
    pub(crate) fn commit_room_person(
        &self,
        room: &str,
        held: &Held,
        join: bool,
        notice: &Value,
    ) -> Result<Option<Entry>> {
        self.commit_room_person_for(room, held, join, notice, None)
    }

    /// [`Self::commit_room_person`] for an invite's room part: `part` is the invite whose done mark for `room` lands in
    /// the join's own transaction (`Store::join_room_person_for`). Only a join carries one.
    pub(crate) fn commit_room_person_for(
        &self,
        room: &str,
        held: &Held,
        join: bool,
        notice: &Value,
        part: Option<&str>,
    ) -> Result<Option<Entry>> {
        let _g = self.emit_lock.locked();
        let written = if join {
            self.store.join_room_person_for(room, (&held.first, &held.ids), notice, part)?
        } else {
            self.store.leave_room_held(room, &held.ids, notice)?
        };
        if let Some(e) = &written {
            let _ = self.events.send(json!({"type": "entry", "rev": e.rev, "entry": e}));
            // A person out of the room keeps no read marker (a later stay starts unread).
            if !join {
                self.store.forget_room_read(room, &held.ids);
            }
        }
        Ok(written)
    }

    /// A person's post in `room`, written with the check that lets it in as ONE step (rule 4): under the membership
    /// lock (the one every join, leave and room edit holds) and the emit lock, `person` still has the open stay `seat`
    /// (under `seat.under`, whichever of their ids that is) the live check found and the room still has the agents it asked about, and only then is the line appended,
    /// stamped with the room's gen as it is in that same step. So a post can't land after its author was taken out,
    /// nor after a re-add (a new stay has a new `joined_gen`: R4).
    ///
    /// A repeat of `nonce` by the same person returns their first line and writes nothing.
    #[cfg(test)]
    pub(crate) fn commit_room_post(
        &self,
        room: &str,
        person: &str,
        seat: &Seat,
        nonce: &str,
        data: &Value,
    ) -> Result<Entry> {
        self.commit_room_post_new(room, person, seat, nonce, &Lane::main(room), data).map(|(e, _)| e)
    }

    /// [`Self::commit_room_post`] saying whether the line is new: `false` for a repeat of `nonce`, which must not start
    /// a second round of answers.
    pub(crate) fn commit_room_post_new(
        &self,
        room: &str,
        person: &str,
        seat: &Seat,
        nonce: &str,
        lane: &Lane,
        data: &Value,
    ) -> Result<(Entry, bool)> {
        let _members = membership_lock();
        let _g = self.emit_lock.locked();
        if !nonce.is_empty()
            && let Some(e) = self.store.find_person_nonce(room, person, nonce, seat.joined)
        {
            return Ok((e, false));
        }
        if self.store.room_open_seat(room, &seat.under) != Some(seat.joined) {
            return Err(PostRefused::NotInRoom.into());
        }
        if room_agents(&self.store, room).ok().as_ref() != Some(&seat.agents) {
            return Err(PostRefused::RoomChanged.into());
        }
        // Held entries go first (they keep their order), and a store that still won't write takes no post at all: a
        // line written ahead of them would be out of order.
        self.flush_unsaved();
        if !self.unsaved.locked().queue.is_empty() {
            return Err(PostRefused::NotWriting.into());
        }
        // A post stores its author's name in the Room view (`room_post::send`), and the line says so.
        let mut data = data.clone();
        crate::chat::names::mark_room(&mut data);
        // The stay and the revoke are checked again in the store's own transaction with the append, so a revoke
        // recorded between the live check and here refuses the post too.
        let Some(e) = self.store.insert_room_post(room, (&seat.under, &seat.ids, seat.joined), lane, &data)? else {
            return Err(PostRefused::NotInRoom.into());
        };
        let _ = self.events.send(json!({"type": "entry", "rev": e.rev, "entry": e}));
        Ok((e, true))
    }
}

/// Why a person's post was not written, for the handler to say.
#[derive(Debug, PartialEq, Eq)]
pub enum PostRefused {
    /// They have no open stay (any more), or it is not the one the post was checked against: a removal, or a removal
    /// and a re-add, came between the check and the append.
    NotInRoom,
    /// The room's agents are not the ones the live check asked about.
    RoomChanged,
    /// The store is not taking writes, so nothing can be written in order.
    NotWriting,
}

impl std::fmt::Display for PostRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotInRoom => "You aren't in that room.",
            Self::RoomChanged => "The room changed while your message was checked; send it again.",
            Self::NotWriting => "This computer can't save messages right now; try again in a moment.",
        })
    }
}

impl std::error::Error for PostRefused {}
