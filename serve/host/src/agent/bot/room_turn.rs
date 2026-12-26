//! A group turn on its actor, under the room it started in (rooms with people, PR C; the decisions are in
//! `chat::room_turn`).
//!
//! The turn fixes its [`RoomBasis`] once, at its start ([`Actor::begin_room_turn`]): who is in the room, the gen, the
//! level. Everything after reads that one snapshot, never the room as it is by then: the lines it writes are stamped with
//! the gen it started in, the process it launches knows the people it started with (`run_members`), and a person who
//! joins meanwhile changes nothing of it. A turn at room level runs on the actor of the room person
//! (`hub::actors`), which holds no session, process or workspace of the owner's.

use super::Actor;
use crate::chat::group::GroupTurn;
use crate::chat::room_pointer;
use crate::chat::room_turn::{Level, RoomBasis, is_room_person};
use crate::room_routines::NOBODY;
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use serde_json::Value;

/// Rule 3 of [`Actor::begin_room_turn`] at room level: the author is the owner, a seated person, or nobody seated (`*`)
/// only when the turn is a group routine's run.
pub(crate) fn author_may_ask(turn: &GroupTurn, people: &[String]) -> Result<(), &'static str> {
    if turn.author == NOBODY {
        return if turn.routine.is_some() {
            Ok(())
        } else {
            Err("only a group routine's run is asked by nobody seated")
        };
    }
    if turn.author != "owner" && !people.contains(&turn.author) {
        return Err("the person who asked is not in the room any more");
    }
    Ok(())
}

/// Step 2 of [`Actor::begin_room_turn`]: the turn of the actor `key` is registered for `people`, and only then is each of them
/// asked live whether they may still use `agent` in `room`; a refusal takes it out again. The author holds the agent (given,
/// or allowed in this room); everyone else only has to be seated: an agent somebody was not given is met as its reader, and
/// the launch narrows by them as the agent's setting says. With the author `*` (a group routine's run) nobody is the author,
/// so every seated person is one of the rest.
pub(crate) async fn live_check(
    hub: &crate::hub::Hub,
    key: &str,
    people: &[String],
    author: &str,
    agent: &str,
    room: &str,
) -> Result<(), &'static str> {
    hub.room_turn_begins(key, people);
    for person in people {
        let standing = crate::chat::room_access::standing(person, agent, room).await;
        let ok = if person == author {
            standing.is_some_and(crate::chat::room_access::Standing::may_run)
        } else {
            standing.is_some()
        };
        if !ok {
            hub.room_turn_ends(key);
            return Err("somebody in the room may not use this agent any more");
        }
    }
    Ok(())
}

/// The owner of a place's session in the store: the bot, or, for a room person's actor, the bot and that person (so the
/// room's owner-level session and each join epoch's own are three different keys).
pub(crate) fn session_owner(cfg: &BotConfig) -> String {
    match cfg.person.as_deref().filter(|p| is_room_person(p)) {
        Some(person) => format!("{}#{person}", cfg.id),
        None => cfg.id.clone(),
    }
}

impl Actor {
    /// Whether this is a room person's actor (the owner's actors are never one, whatever their bot's config says).
    pub(super) fn is_room_actor(&self) -> bool {
        self.cfg.person.as_deref().is_some_and(is_room_person)
    }

    /// Whether a revoke or an access change ended this room turn (`Hub::end_room_turns_of` takes it out of the registry
    /// before it stops the actor, a normal end leaves it until `end_room_turn`): its open cards are withdrawn, not parked.
    pub(super) fn ended_by_access(&self) -> bool {
        self.is_room_actor() && !self.hub.room_turn_registered(&self.rt)
    }

    /// The gen a line written now by this turn is stamped with: the gen the turn started in. `None` outside a group turn.
    pub(super) fn turn_stamp(&self) -> Option<i64> {
        self.turn_basis.as_ref().map(|b| b.room_gen)
    }

    /// The room's snapshot for this turn, at room level: the list the process, its token and its recall see.
    pub(super) fn room_members(&self) -> Option<crate::agent::hq::Members> {
        let basis = self.turn_basis.as_ref().filter(|b| b.level() == Level::Room)?;
        let author = self.active_group.as_ref().map_or_else(|| "owner".to_owned(), |g| g.author.clone());
        Some(crate::agent::hq::Members::Room { people: basis.people.clone(), author, room_gen: basis.room_gen })
    }

    /// The room message this turn answers: the newest one of the room's lane that was written in the gen the turn
    /// started in or before (a join since stamps its lines later, and the joiner is no one of the basis) and that every
    /// person of the basis is shown (`seen_by` the basis' floor), so the post the run makes is shown to them as well and
    /// to nobody who is not in the basis. A turn answering a batch of messages stands under the last of them, as its reply
    /// does. `None` outside a room turn, or with no such message (the post then names none and only the owner sees it).
    pub(super) fn room_trigger(&self) -> Option<String> {
        let (basis, group) =
            (self.turn_basis.as_ref().filter(|b| b.level() == Level::Room)?, self.active_group.as_ref()?);
        let recent = self.hub.store.messages_after(&group.lane, 0, 20).ok()?;
        basis.trigger_among(&self.hub.store, recent)
    }

    /// Starts `turn` under the room as it is now, or says why not. Checked in this order:
    ///
    /// 1. the room's people are the ones the turn's prompt was composed for (a join, or a leave of the last, between
    ///    the prompt and now means the prompt was written for another room: the turn does not run), and this actor is
    ///    the one for that level;
    /// 2. a turn at room level is registered (`Hub::room_turn_begins`), and only then is every basis person asked live
    ///    whether they may still use this agent: a revoke writes no room row, so one that lands after the registration
    ///    finds the turn and stops it, and one before it is seen by the check;
    /// 3. the author is the owner, nobody seated (`*`, only a group routine's run: `room_routines`), or in the basis (a person
    ///    who left asked nothing more).
    ///
    /// On `Ok` the basis is the turn's until [`Self::end_room_turn`].
    pub(super) async fn begin_room_turn(&mut self, turn: &GroupTurn) -> Result<(), &'static str> {
        let room = &turn.lane.chat;
        let now = RoomBasis::read(&self.hub.store, room);
        if !now.still_composed_for(turn.basis.as_ref(), self.is_room_actor()) {
            return Err("the room's people changed before the turn started");
        }
        if now.level() == Level::Room {
            author_may_ask(turn, &now.people)?;
            // No agent behind the row (a native row never gets here): nobody could be checked, so no turn.
            let Some(agent) = self.cfg.hq_agent.as_deref().map(str::to_owned) else {
                return Err("this row has no kith agent behind it");
            };
            live_check(&self.hub, &self.rt, &now.people, &turn.author, &agent, room).await?;
        }
        self.turn_basis = Some(now);
        Ok(())
    }

    /// A card of this room turn (rule 7): it opens in the owner's own chat with the agent, where only they answer it, with
    /// the actor that waits on it named so the answer finds it (`Hub::send_cmd`); the room's "waiting" pointer follows it
    /// (`add_room_pointer`). `data` is the card as the person's own chat would show it.
    pub(super) fn add_room_card(&self, mut data: Value) -> Option<Entry> {
        let agent = self.cfg.hq_agent.clone()?;
        let chat = crate::cards::chat_for(&self.hub, "", &agent);
        let room_name = self.hub.store.bot(&self.lane.chat).ok().flatten().map(|r| r.config.name).unwrap_or_default();
        data["author"] = chat.id.clone().into();
        data["actor"] = self.rt.clone().into();
        data["room"] = self.lane.chat.clone().into();
        data["personName"] = format!("everyone in {room_name}").into();
        let own = Lane::main(&chat.id);
        let turn = self.hub.store.max_turn(&chat.id);
        self.hub.add_entry_from(&own, EntryKind::Permission, turn, &data, None)
    }

    /// The room's "waiting" pointer for the card `card` (`chat::room_pointer`): written once the card's row is linked to
    /// its entry, since a person is shown it only while that row is open. If the card closed before this landed (nothing
    /// was there to close), the pointer closes at once.
    pub(super) fn add_room_pointer(&self, card: &Entry) {
        let turn = self.turn.unwrap_or_else(|| self.hub.store.max_turn(&self.home.chat));
        let on = card.data["waitingOn"].as_str().unwrap_or("owner");
        let ask = if on == "owner" {
            Value::Null
        } else {
            serde_json::json!({"title": card.data["title"], "options": card.data["options"], "input": card.data["input"]})
        };
        let data = room_pointer::data_ask(&card.id, &self.cfg.name, on, card.data["ownerName"].as_str(), &ask);
        if self.add(EntryKind::Notice, turn, data).is_none() {
            return;
        }
        if let Some(now) = self.hub.store.entry(&card.id).filter(|c| c.data["status"] != "pending") {
            room_pointer::card_closed(
                &self.hub,
                &card.id,
                now.data["status"].as_str().unwrap_or("cancelled"),
                &now.data,
            );
        }
    }

    /// The group turn is over (it answered, failed, was stopped or the bot shut down): its snapshot and its place in the
    /// registry go.
    pub(super) fn end_room_turn(&mut self) {
        self.turn_basis = None;
        if self.is_room_actor() {
            self.hub.room_turn_ends(&self.rt);
        }
    }
}
