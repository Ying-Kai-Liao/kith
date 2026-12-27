//! Who started the run behind an owner card: "<agent>, <label>" in the entry's `chain` and in the push heading, so the
//! owner knows who is asking before they say yes.
//!
//! The label is read from what the run's token already holds and decides nothing: no access, approver, allow-rule,
//! once-grant, resume or edge code reads it, or `data["chain"]`.

use crate::runauth::{RunIdentity, TokenScope};

const ASKED_BY: &str = "asked by ";
const ROUTINE: &str = "routine ";
/// A routine whose id means nothing to a person.
const A_ROUTINE: &str = "a routine";
/// A follow-up's token holds only its job id, so it cannot name what it follows.
const A_FOLLOW_UP: &str = "a follow-up";
const CHANNEL: &str = "from a channel";
const APP_CHAT: &str = "from your app chat";
const TERMINAL: &str = "from your terminal";
/// Said when nothing tells who started it, never a guess.
const COMMAND: &str = "from a command on this Mac";

/// The longest job id or agent name a card shows, in characters.
const NAME_MAX: usize = 40;

/// "<agent>, <label>" for an owner run's card. A person's or a guest's run has none.
pub(super) fn chain(who: &RunIdentity) -> Option<String> {
    if who.scope != TokenScope::OwnerAsk || !who.person.is_empty() {
        return None;
    }
    Some(format!("{}, {}", who.agent, label(who)))
}

fn label(who: &RunIdentity) -> String {
    let fallback = || COMMAND.to_owned();
    if let Some(reply) = &who.reply {
        let by = reply.asked_by.as_deref().and_then(|a| named(&visible(a)));
        return by.map_or_else(fallback, |a| format!("{ASKED_BY}{a}"));
    }
    let session = who.session.strip_prefix("run:o:").unwrap_or(&who.session);
    if let Some(job) = who.schedule.as_deref().or_else(|| session.strip_prefix("schedule:")) {
        return routine(job, &who.agent).unwrap_or_else(fallback);
    }
    let channel = session.rsplit_once('#').is_some_and(|(key, agent)| {
        agent == who.agent && key.contains(':') && !key.starts_with("continue:") && !key.starts_with("acp:")
    });
    if who.owner_channel || channel {
        return CHANNEL.to_owned();
    }
    if session.strip_prefix("acp:").and_then(|s| s.split_once(':')).is_some_and(|(chat, _)| !chat.is_empty()) {
        return APP_CHAT.to_owned();
    }
    if who.interactive { TERMINAL.to_owned() } else { fallback() }
}

/// The label of a job's turn, `<agent>:<job>:<engine>`. `None` when it isn't one of this agent's.
fn routine(turn: &str, agent: &str) -> Option<String> {
    let mut parts = turn.split(':');
    let (by, job, engine) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || by != agent || engine.is_empty() {
        return None;
    }
    // Judged before the cap, which could cut an id short enough to pass for a word.
    let job = visible(job);
    if job.starts_with("fu-") {
        return Some(A_FOLLOW_UP.to_owned());
    }
    if generated(&job) {
        return Some(A_ROUTINE.to_owned());
    }
    named(&job).map(|j| format!("{ROUTINE}{j}"))
}

/// A name from the token without what a reader can't see and could be misled by.
fn visible(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
                | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
                | '\u{e0000}'..='\u{e007f}')
    };
    name.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_owned()
}

/// A [`visible`] name cut to what a card shows; `None` when nothing is left.
fn named(name: &str) -> Option<String> {
    Some(name.chars().take(NAME_MAX).collect::<String>()).filter(|n| !n.is_empty())
}

/// Whether a job id is a UUID or holds a long hex run. A word such as `deadbeef`, or a date, is not one.
fn generated(job: &str) -> bool {
    let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
    let parts: Vec<&str> = job.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let run = |p: &&str| {
        hex(p)
            && (p.len() >= 16
                || (p.len() >= 8
                    && p.chars().any(|c| c.is_ascii_digit())
                    && p.chars().any(|c| c.is_ascii_alphabetic())))
    };
    let uuid = |w: &[&str]| w.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && w.iter().all(|p| hex(p));
    parts.iter().any(run) || parts.windows(5).any(uuid)
}
