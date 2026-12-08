//! Who answers a room turn: the members a message @-mentions, or everyone.

use super::{handles, mentions};
use crate::store::{BotConfig, Entry};

/// Who answers: the members @-mentioned since the user's last message, or everyone
/// when nobody (or `@all` / `@everyone`) is.
///
/// In a room with people (`with_people`) only a member somebody @-mentions answers, never everyone: no mention starts
/// nothing, and `@all` is not a mention (rule 6; the author is not asked to pay for a whole room).
pub(crate) fn responders<'a>(members: &'a [BotConfig], messages: &[Entry], with_people: bool) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter_map(|e| e.data["text"].as_str()).collect();
    let named: Vec<&BotConfig> =
        members.iter().filter(|m| texts.iter().any(|t| handles(&m.name).iter().any(|h| mentions(t, h)))).collect();
    if with_people {
        return named;
    }
    let everyone = texts.iter().any(|t| mentions(t, "all") || mentions(t, "everyone"));
    if everyone || named.is_empty() { members.iter().collect() } else { named }
}
