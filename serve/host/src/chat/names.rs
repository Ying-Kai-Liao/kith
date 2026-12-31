//! What a person is called, decided here and nowhere else.
//!
//! Two views. [`View::Owner`] is the computer's owner: the person's account name, else the name the owner typed, else
//! [`GUEST`]. [`View::Room`] is everyone else, and any text written into a room: the account name, else [`GUEST`]. The
//! typed name is the owner's private label, so it never takes the Room view. Neither view is ever an id or holds an `@`.
//! An outside bot's person row keeps its own name.
//!
//! A line that stores a name for the room says so ([`mark_room`]). The Room view takes a stored name only from such a
//! line ([`Stored`]): an older line may hold the typed name, so for a person this computer has forgotten it reads
//! [`GUEST`].
//!
//! Stored lines and cards are never edited: they are named again on each read ([`for_owner`], [`shown_data`] in
//! `room_post`), so a name that arrives or changes late shows on old lines too.
//!
//! A person in a room is told apart by [`Store::person_key`], a random word per person, never by their id (an old id is
//! made from the name the owner typed).

use crate::store::Store;
use serde_json::Value;

/// What a person nobody can name is called.
pub const GUEST: &str = "A guest";

/// The most characters of an account name kept.
const MAX_NAME: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Owner,
    Room,
}

/// The mark, on a line's `data`, that the name stored on it is a Room view name. Never sent to a member or a bot.
const NAME_VIEW: &str = "nameView";

/// Marks `data` as a line whose stored name was written in the Room view.
pub fn mark_room(data: &mut Value) {
    data[NAME_VIEW] = "room".into();
}

/// The name kept on a line about a person, with whether the line says it may be shown to the room.
#[derive(Clone, Copy, Debug)]
pub struct Stored<'a> {
    name: &'a str,
    room: bool,
}

impl<'a> Stored<'a> {
    /// No line to fall back on.
    pub const NONE: Stored<'static> = Stored { name: "", room: false };

    /// A name from somewhere that has no mark: the owner's view alone takes it.
    pub fn unmarked(name: &'a str) -> Self {
        Stored { name, room: false }
    }

    /// `name` as the line `data` keeps it.
    pub fn on(data: &Value, name: &'a str) -> Self {
        Stored { name, room: data[NAME_VIEW] == "room" }
    }
}

/// `name` as one plain line: no control or text-direction characters, at most [`MAX_NAME`] characters, and nothing
/// with an `@` (an address is not a name). `None` when nothing is left.
pub fn clean(name: &str) -> Option<String> {
    let direction =
        |c: char| matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let line: String = name.chars().filter(|c| !direction(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let cut: String = line.trim().chars().take(MAX_NAME).collect();
    let cut = cut.trim_end();
    (!cut.is_empty() && !cut.contains('@')).then(|| cut.to_owned())
}

/// The name the owner typed, when `name` is one: a person invited without a name is stored under their generated id.
pub fn typed<'a>(name: &'a str, ids: &[String]) -> Option<&'a str> {
    let name = name.trim();
    let generated = name.starts_with("guest-") && ids.iter().any(|i| i == name);
    (!name.is_empty() && !name.contains('@') && !generated).then_some(name)
}

/// The account name of the person held under any of `ids`.
fn account_name(store: &Store, ids: &[String]) -> Option<String> {
    ids.iter().find_map(|i| store.account_name(i))
}

/// What the person held under `ids` (current id first) is called in `view`. `stored` is the name kept on a line about
/// them: it is what a person this computer has forgotten is still called, unless it is their id, and to the room only
/// when the line is marked ([`mark_room`]).
pub fn shown_name(store: &Store, ids: &[String], stored: Stored<'_>, view: View) -> String {
    let mut all = ids.to_vec();
    for alias in ids.iter().flat_map(|i| store.person_aliases(i)) {
        if !all.contains(&alias) {
            all.push(alias);
        }
    }
    let row = all.iter().find_map(|i| store.person(i));
    if all.iter().any(|i| store.bot_guest_of_person(i).is_some()) {
        return row.map_or_else(|| GUEST.to_owned(), |r| r.name);
    }
    if let Some(name) = account_name(store, &all) {
        return name;
    }
    let name = match &row {
        Some(row) if view == View::Owner => typed(&row.name, &all),
        Some(_) => None,
        None => {
            typed(stored.name, &all).filter(|n| (view == View::Owner || stored.room) && !all.iter().any(|i| i == n))
        }
    };
    name.unwrap_or(GUEST).to_owned()
}

/// [`shown_name`] of one id, with no line to fall back on.
pub fn name_of(store: &Store, person: &str, view: View) -> String {
    shown_name(store, &[person.to_owned()], Stored::NONE, view)
}

/// The People list's two names for the person `id`: what the owner is shown, and the name the owner gave them when
/// their account name differs from it. `label` is kith-auth's, which the list prefers to the host's own.
pub fn listed(store: &Store, id: &str, label: &str) -> (String, Option<String>) {
    let ids = [id.to_owned()];
    let host = store.person(id).map(|p| p.name).unwrap_or_default();
    let typed = typed(label, &ids).or_else(|| typed(&host, &ids)).map(str::to_owned);
    match account_name(store, &ids) {
        Some(account) => {
            let other = typed.filter(|t| *t != account);
            (account, other)
        }
        None => (typed.unwrap_or_else(|| GUEST.to_owned()), None),
    }
}

/// `text` with each `old` that stands as a word of its own replaced by `new`.
fn replace_word(text: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in text.match_indices(old) {
        let end = at + old.len();
        let joined = text[..at].chars().next_back().is_some_and(char::is_alphanumeric)
            || text[end..].chars().next().is_some_and(char::is_alphanumeric);
        if joined {
            continue;
        }
        out.push_str(&text[from..at]);
        out.push_str(new);
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

pub(crate) fn rename_in(value: &mut Value, old: &str, new: &str) {
    if !old.is_empty()
        && old != new
        && let Some(text) = value.as_str()
    {
        *value = replace_word(text, old, new).into();
    }
}

/// The line a join or a leave reads as.
pub fn membership_line(joined: bool, name: &str) -> String {
    if joined { format!("{name} joined · sees this room from now on") } else { format!("{name} left") }
}

/// Who asked for the invitation that the pointer `data` is about, from its card.
pub fn proposer(store: &Store, data: &Value) -> Option<String> {
    let card = store.entry(data["card"].as_str()?)?;
    card.data["roomInvite"]["person"].as_str().map(str::to_owned)
}

/// The owner's copy of an entry's `data`, each name of a room's person as it is now: who wrote a line, a join or a
/// leave, a room's invitation or hold card and its pointer. Never stored. The words a card keeps for the person
/// (`cards::person_copy`) are not the owner's to be sent.
pub fn for_owner(store: &Store, data: &mut Value) {
    if let Some(card) = data.as_object_mut() {
        card.remove(crate::cards::person_copy::FIELD);
    }
    if data["sender"]["botId"].is_null()
        && let Some(person) = data["sender"]["person"].as_str().map(str::to_owned)
    {
        let stored = data["sender"]["name"].as_str().unwrap_or_default();
        data["sender"]["name"] = shown_name(store, &[person], Stored::on(data, stored), View::Owner).into();
    }
    if let Some(joined) = match data["notice"].as_str() {
        Some("personJoined") => Some(true),
        Some("personLeft") => Some(false),
        _ => None,
    } && let Some(person) = data["person"]["id"].as_str().map(str::to_owned)
    {
        let stored = data["person"]["name"].as_str().unwrap_or_default();
        let name = shown_name(store, &[person], Stored::on(data, stored), View::Owner);
        data["text"] = membership_line(joined, &name).into();
        data["person"]["name"] = name.into();
    }
    if (data["roomAllow"].is_object() || data["roomInvite"].is_object())
        && let Some(person) = data["person"].as_str().map(str::to_owned)
    {
        let old = data["personName"].as_str().unwrap_or_default().to_owned();
        let new = shown_name(store, &[person], Stored::on(data, &old), View::Owner);
        for key in ["title", "detail"] {
            if let Some(v) = data.get_mut(key) {
                rename_in(v, &old, &new);
            }
        }
        if let Some(options) = data.get_mut("options").and_then(Value::as_array_mut) {
            for option in options {
                if let Some(v) = option.get_mut("name") {
                    rename_in(v, &old, &new);
                }
            }
        }
        data["personName"] = new.into();
    }
    if data["proposer"].is_string()
        && let Some(person) = proposer(store, data)
    {
        let old = data["proposer"].as_str().unwrap_or_default().to_owned();
        let new = shown_name(store, &[person], Stored::on(data, &old), View::Owner);
        if let Some(v) = data.get_mut("text") {
            rename_in(v, &old, &new);
        }
        data["proposer"] = new.into();
    }
}

#[cfg(test)]
mod tests;
