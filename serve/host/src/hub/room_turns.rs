//! The room turns running as a room person (rooms with people, PR C): who each is for, so a revoke can end the turns
//! whose basis holds the person (rule 12) and nothing else.
//!
//! A turn registers BEFORE it asks the authority whether every basis person may still use the agent, and leaves when
//! it ends. A revoke writes no room row, so this ordering is what closes the race: a revoke after the registration finds
//! the turn here and stops it; a revoke before it is seen by the live check that follows.

use super::{Hub, TurnStamp};
use crate::LockExt;
use crate::agent::bot::{Cmd, person_of};
use crate::chat::group::membership_lock;
use crate::store::{Entry, EntryKind, Lane};
use serde_json::Value;

impl Hub {
    /// The turn of the actor `key` runs for `people` (its basis).
    pub fn room_turn_begins(&self, key: &str, people: &[String]) {
        self.room_turns.locked().insert(key.to_owned(), people.to_vec());
    }

    /// The turn of the actor `key` is over, or never started.
    pub fn room_turn_ends(&self, key: &str) {
        self.room_turns.locked().remove(key);
    }

    /// The owner's own message in `lane`. In a group it is stamped with the room's gen, read under the membership lock in
    /// the same step as the append (as a person's post is, `commit_room_post`), so a turn later reads it by where it
    /// stands: written with people in the room or not (rule 3).
    pub fn add_owner_post(&self, lane: &Lane, turn: i64, data: &Value, group: bool) -> Option<Entry> {
        if !group {
            return self.add_entry(lane, EntryKind::User, turn, data);
        }
        let _members = membership_lock();
        let room_gen = self.store.room_gen(&lane.chat);
        self.add_entry_from(lane, EntryKind::User, turn, data, Some(room_gen))
    }

    /// The owner's task started from a room: written into `topic`, aside or not as the room is.
    pub fn add_owner_task_in(&self, lane: &Lane, turn: i64, data: &Value, topic: String, aside: bool) -> Option<Entry> {
        self.add_entry_topic(lane, EntryKind::User, turn, data, None, TurnStamp { topic: Some(topic), aside })
    }

    /// Whether the actor `key` still has a turn in the registry (a revoke takes an ended one out first).
    pub fn room_turn_registered(&self, key: &str) -> bool {
        self.room_turns.locked().contains_key(key)
    }

    /// The people the actor `key` runs a room turn for now.
    #[cfg(test)]
    pub fn room_turn_of(&self, key: &str) -> Option<Vec<String>> {
        self.room_turns.locked().get(key).cloned()
    }

    /// Every id a room person has run as in a room `person` has had a stay in, whatever the epoch: what the sweep of claims,
    /// helpers and doors after a revoke or a removal must name too (a run a restarted host no longer knows has no entry
    /// above, only its claim). A door claim names its basis people, so a sweep of the person ends it; a room id alone in a door
    /// sweep ends no room door, on purpose (this over-names every epoch: matching on the room id would also end a door of an
    /// epoch the person was never part of).
    pub fn room_person_ids_of(&self, person: &str) -> Vec<String> {
        let mut ids = Vec::new();
        for room in self.store.rooms_with_person(person) {
            for stay in self.store.room_stays(&room) {
                let id = crate::chat::room_turn::room_person_id(&room, stay.joined_gen);
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Ends every room turn whose basis holds `person` (and anything queued behind it on those actors): their actors
    /// stop, which kills the agent process and what it started. Returns the room person ids they ran as, for the sweep of
    /// their claims, helpers and doors that follows a revoke or a removal.
    pub fn end_room_turns_of(&self, person: &str) -> Vec<String> {
        // Taken out of the registry now, before the stop: the actor sees it is gone when its turn ends and withdraws what it
        // opened since the cards were read, rather than parking it (`Actor::ended_by_access`).
        let mut turns = self.room_turns.locked();
        let keys: Vec<String> =
            turns.iter().filter(|(_, people)| people.iter().any(|p| p == person)).map(|(k, _)| k.clone()).collect();
        for key in &keys {
            turns.remove(key);
        }
        drop(turns);
        let mut ids = Vec::new();
        for key in keys {
            if let Some(id) = person_of(&key)
                && !ids.iter().any(|i| i == id)
            {
                ids.push(id.to_owned());
            }
            if let Err(error) = self.send_to_actor(&key, Cmd::Stop) {
                tracing::warn!(error = format!("{error:#}"), person, "couldn't stop a room turn");
            }
        }
        ids
    }

    /// The ids a room person ran as in epochs `person` was part of: for each of their stays, every room person id whose
    /// join gen falls inside it (a stay holds from its join to just before its leave). Unlike `room_person_ids_of`, never
    /// an epoch from before they joined or after they left, whose turns had a basis without them. Found from the stored
    /// stays, so it still names a turn the registry lost in a host restart.
    pub fn room_person_ids_holding(&self, person: &str) -> Vec<String> {
        let mut ids = Vec::new();
        for room in self.store.rooms_with_person(person) {
            let stays = self.store.room_stays(&room);
            for mine in stays.iter().filter(|s| s.person == person) {
                for stay in &stays {
                    let inside =
                        stay.joined_gen >= mine.joined_gen && mine.left_gen.is_none_or(|l| stay.joined_gen < l);
                    let id = crate::chat::room_turn::room_person_id(&room, stay.joined_gen);
                    if inside && !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
        ids
    }

    /// Ends every room turn whose basis holds `person` and withdraws the open cards of those turns (an access change or a
    /// revoke): the running turns' ids, and the stored epochs they may have had before a restart. The one place a room
    /// turn's cards close. Returns the room person ids of the turns that were running, for the sweep that follows a revoke.
    pub fn end_room_turns_and_cards_of(&self, person: &str) -> Vec<String> {
        // Her holds and what waits on them go first (the architect's order): nothing she asked can run after this, then her turns end.
        crate::chat::room_hold::drop_person(self, &[person.to_owned()], false);
        self.end_room_turns_and_cards_keeping_holds(person)
    }

    /// [`Self::end_room_turns_and_cards_of`] without touching her holds: an access taken away that is not hers as a whole.
    pub fn end_room_turns_and_cards_keeping_holds(&self, person: &str) -> Vec<String> {
        let running = self.end_room_turns_of(person);
        let mut ids = running.clone();
        for id in self.room_person_ids_holding(person) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for id in &ids {
            crate::cards::withdraw_room_person(self, id);
        }
        running
    }
}
