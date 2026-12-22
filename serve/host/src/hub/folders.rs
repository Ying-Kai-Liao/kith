//! The folder each place of a bot works in (see `agent::folder`): checking a client's pick, applying it, and
//! ending the sessions it makes stale.

use super::Hub;
use crate::LockExt as _;
use crate::agent::bot::{self, Cmd};
use crate::agent::folder::{self, Change, Pick};
use crate::agent::hq::{self, ProjectExt as _};
use crate::store::{BotConfig, Lane, lane_key};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::path::Path;

/// A pick that passed [`Hub::check_change`]: what to store (None: forget the place's own pick) and the folder it
/// is, for the recent list.
pub struct Checked {
    pick: Option<Pick>,
    path: String,
}

impl Hub {
    /// Whether `change` names something real: a project hq knows, a folder inside the browsable roots (stored
    /// resolved). None when the client asked for nothing.
    pub async fn check_change(&self, change: Change) -> Result<Option<Checked>> {
        Ok(Some(match change {
            Change::Nothing => return Ok(None),
            Change::Clear => Checked { pick: None, path: String::new() },
            Change::Set(Pick::Project(id)) => {
                if !folder::valid_project_id(&id) {
                    bail!("`{id}` isn't a project id (lowercase words joined by dashes)");
                }
                let listed = hq::projects(true).await?;
                let project = listed.iter().find(|p| p.id == id).ok_or_else(|| anyhow!("unknown project {id}"))?;
                Checked { path: project.folder().unwrap_or_default(), pick: Some(Pick::Project(id)) }
            }
            Change::Set(Pick::Folder(path)) => {
                let canon = tokio::task::spawn_blocking(move || folder::check(Path::new(&path))).await??;
                let path = canon.to_string_lossy().into_owned();
                Checked { pick: Some(Pick::Folder(path.clone())), path }
            }
        }))
    }

    /// The bot a folder can be set for, in a place it talks: its own chat or one of its threads, or one of its
    /// group lanes. A group has no agent of its own.
    fn folder_place(&self, bot_id: &str, lane: &Lane) -> Result<BotConfig> {
        let cfg = self.store.bot(bot_id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
        if cfg.is_group() {
            bail!("A group has no folder of its own; set the folder of a member in it");
        }
        if lane.chat == bot_id {
            if let Some(root) = &lane.thread {
                let ok = self.store.entry(root).is_some_and(|e| e.bot_id == bot_id && e.thread_id.is_none());
                if !ok {
                    bail!("unknown thread");
                }
            }
        } else {
            let group = self.store.bot(&lane.chat)?.filter(|r| !r.deleted && r.config.is_group());
            if lane.thread.is_some() || !group.is_some_and(|g| g.config.members.iter().any(|m| m == bot_id)) {
                bail!("{bot_id} isn't in that group");
            }
        }
        Ok(cfg)
    }

    /// Makes `checked` the folder of `bot_id`'s `lane`. When that changes where the place works, its session ends
    /// (see [`Hub::reset_place`]); setting what it already works in changes nothing. Whether the place moved.
    pub fn apply_change(&self, bot_id: &str, lane: &Lane, checked: &Checked) -> Result<bool> {
        let cfg = self.folder_place(bot_id, lane)?;
        let before = folder::effective(&self.store, &cfg, lane);
        if Pick::load(&self.store, bot_id, lane) == checked.pick {
            return Ok(false);
        }
        Pick::save(&self.store, bot_id, lane, checked.pick.as_ref())?;
        if let Some(pick) = &checked.pick
            && let Err(error) = folder::record_recent(&self.store, pick, &checked.path)
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't note the recent folder");
        }
        let moved = folder::effective(&self.store, &cfg, lane).pick != before.pick;
        if moved {
            self.reset_place(bot_id, lane);
        }
        // Clients read the place again: the bot's event is the one they already follow.
        self.emit_bot(bot_id);
        if lane.chat != bot_id {
            self.emit_bot(&lane.chat);
        }
        Ok(moved)
    }

    /// `setPlaceFolder`: the place's new folder, as clients read it.
    pub async fn set_place_folder(&self, bot_id: &str, lane: &Lane, change: Change) -> Result<Value> {
        let Some(checked) = self.check_change(change).await? else {
            bail!("give one of `project`, `folder` or `clear`");
        };
        self.apply_change(bot_id, lane, &checked)?;
        self.place_folder(bot_id, lane).await
    }

    /// `setRoomProject`: makes `change` (a project, or `clear`) the project of the group room `room_id`, which every
    /// member's lane in the room works in, an agent that joins later included (see `agent::folder`). Setting one drops
    /// the members' own picks for the room's lane, so all of them work in it. A member whose folder moved starts afresh
    /// in every place it has in the room (threads and room people too); one already in it keeps its sessions. The room's project after the change (null: none).
    pub async fn set_room_project(&self, room_id: &str, change: Change) -> Result<Option<String>> {
        if matches!(change, Change::Set(Pick::Folder(_))) {
            bail!("a room works in a project: give `project` or `clear`");
        }
        let Some(checked) = self.check_change(change).await? else {
            bail!("give `project` or `clear`");
        };
        let project = match &checked.pick {
            Some(Pick::Project(id)) => Some(id.clone()),
            _ => None,
        };
        let lane = Lane::main(room_id);
        let moved = {
            // Under the membership lock, so a member added at the same moment is either here or reads the new project.
            let _members = crate::chat::group::membership_lock();
            let row = self.store.bot(room_id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown room"))?;
            if !row.config.is_group() {
                bail!("only a group room has a project of its own");
            }
            let members: Vec<BotConfig> = (row.config.members.iter())
                .filter_map(|id| self.store.bot(id).ok().flatten())
                .filter(|r| !r.deleted && !r.config.is_group())
                .map(|r| r.config)
                .collect();
            let before: Vec<_> = members.iter().map(|m| folder::effective(&self.store, m, &lane).pick).collect();
            let mut cfg = row.config;
            cfg.project.clone_from(&project);
            {
                let _g = self.emit_lock.locked();
                self.store.save_bot(&cfg)?;
            }
            if project.is_some() {
                for m in &members {
                    Pick::save(&self.store, &m.id, &lane, None)?;
                }
            }
            let after = members.iter().map(|m| folder::effective(&self.store, m, &lane).pick);
            members
                .iter()
                .zip(before)
                .zip(after)
                .filter(|((_, b), a)| b != a)
                .map(|((m, _), _)| m.id.clone())
                .collect::<Vec<_>>()
        };
        if let Some(pick) = &checked.pick
            && let Err(error) = folder::record_recent(&self.store, pick, &checked.path)
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't note the recent folder");
        }
        for member in &moved {
            self.reset_room_places(member, room_id);
            self.emit_bot(member);
        }
        self.emit_bot(room_id);
        // A set, changed or cleared project reaches (or leaves) every person in the room, in their 1:1s too: their runs
        // started in one they no longer have through this room end. Sent for any change, so none depends on a belief.
        for person in self.store.room_open_people(room_id) {
            self.recheck_project_access(&crate::remote::core_revokes::held_under(&person).await);
        }
        Ok(project)
    }

    /// The folder of `bot_id`'s `lane` as clients read it; null for a group.
    pub async fn place_folder(&self, bot_id: &str, lane: &Lane) -> Result<Value> {
        let Some(row) = self.store.bot(bot_id)?.filter(|r| !r.deleted && !r.config.is_group()) else {
            return Ok(Value::Null);
        };
        let eff = folder::effective(&self.store, &row.config, lane);
        let projects = match eff.pick {
            Some(Pick::Project(_)) => hq::projects_soon().await,
            _ => Vec::new(),
        };
        Ok(folder::describe(&eff, &row.config, &projects))
    }

    /// The place's session is over: forget it, drop a turn the last host process cut off there, and tell the actor
    /// that runs it to stop its turn and restart its agent.
    pub(crate) fn reset_place(&self, bot_id: &str, lane: &Lane) {
        self.forget_stored(bot_id, lane);
        bot::forget_inflight(&self.store, bot_id, lane);
        if let Err(error) = self.send_cmd(bot_id, Cmd::ResetPlace { lane: lane.clone() }) {
            tracing::warn!(bot = bot_id, error = format!("{error:#}"), "couldn't reset a place");
        }
    }

    /// The room's folder for `bot_id` changed (`folder::room_project`): every place it has in the room `room_id` starts
    /// afresh, its main lane, its threads there and its room people's places, running or retired. Their stored sessions
    /// are emptied (as `forget_group_sessions` does), their cut-off turns dropped, and each running actor there reset.
    pub(crate) fn reset_room_places(&self, bot_id: &str, room_id: &str) {
        let in_room = |place: &str| place.split_once('/').map_or(place, |(chat, _)| chat) == room_id;
        let sessions = [format!("lane.session.{bot_id}@"), format!("lane.session.{bot_id}#")];
        for key in sessions.iter().flat_map(|prefix| self.store.kv_prefix(prefix)) {
            let Some((_, place)) = key.split_once('@') else { continue };
            if in_room(place)
                && self.store.kv_get(&key).is_some_and(|s| !s.is_empty())
                && let Err(error) = self.store.kv_set(&key, "")
            {
                tracing::warn!(bot = bot_id, error = format!("{error:#}"), "couldn't forget a room session");
            }
        }
        for key in self.store.kv_prefix(&format!("turn.inflight.{bot_id}|")) {
            if bot::place_of(key.trim_start_matches("turn.inflight.")).chat == room_id
                && let Err(error) = self.store.kv_set(&key, "")
            {
                tracing::warn!(bot = bot_id, error = format!("{error:#}"), "couldn't clear a running-turn record");
            }
        }
        for home in self.homes_in(bot_id, room_id) {
            if let Err(error) = self.send_cmd(bot_id, Cmd::ResetPlace { lane: home }) {
                tracing::warn!(bot = bot_id, error = format!("{error:#}"), "couldn't reset a place");
            }
        }
    }

    fn forget_stored(&self, bot_id: &str, lane: &Lane) {
        let forgotten = if *lane == Lane::main(bot_id) {
            self.store.set_session(bot_id, None)
        } else {
            self.store.kv_set(&lane_key("session", bot_id, lane), "")
        };
        if let Err(error) = forgotten {
            tracing::warn!(bot = bot_id, error = format!("{error:#}"), "couldn't forget the session of a place");
        }
    }

    /// The bot's default folder changed: the stored sessions of its places that follow it (no folder of their own, in
    /// no room with a project) end, so a place without a running actor starts afresh too. (Running actors do the rest
    /// on `Reconfigure`.)
    pub(super) fn reset_inheriting_stored(&self, cfg: &BotConfig) {
        let bot_id = cfg.id.as_str();
        let inherits = |lane: &Lane| folder::follows_default(&self.store, bot_id, lane);
        let main = Lane::main(bot_id);
        if inherits(&main) {
            self.forget_stored(bot_id, &main);
            bot::forget_inflight(&self.store, bot_id, &main);
        }
        // Places that were cut off mid-turn but never stored a session.
        for key in self.store.kv_prefix(&format!("turn.inflight.{bot_id}|")) {
            let lane = bot::place_of(key.trim_start_matches("turn.inflight."));
            if inherits(&lane) {
                bot::forget_inflight(&self.store, bot_id, &lane);
            }
        }
        let prefix = format!("lane.session.{bot_id}@");
        for key in self.store.kv_prefix(&prefix) {
            let Some(place) = key.strip_prefix(&prefix) else { continue };
            let lane = match place.split_once('/') {
                Some((chat, root)) => Lane::in_thread(chat, root),
                None => Lane::main(place),
            };
            if self.store.kv_get(&key).is_some_and(|s| !s.is_empty()) && inherits(&lane) {
                self.forget_stored(bot_id, &lane);
                bot::forget_inflight(&self.store, bot_id, &lane);
            }
        }
    }
}
