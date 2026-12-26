//! Codex's "Warning: failed to inspect capability root <uri>: No such file or directory (os error 2)": codex looks for
//! `<root>/.agents/skills` in each folder a run may write, and codex-acp sends what it couldn't find as the agent's own
//! text (`agent_message_chunk`), one line and a blank line per folder, before the reply. Kith doesn't make those
//! folders (they'd be stray `.agents/skills` in people's directories), so the ACP reader drops exactly these lines
//! before anything stores or shows them. Only a whole line from its start counts: a line that merely mentions the
//! warning, or any other warning, stays. Text that could still turn into such a line waits for the rest of it, across
//! chunks; whatever else comes from the agent (any message that isn't that session's text chunk) releases it first.

use serde_json::{Value, json};
use std::collections::HashMap;

const PREFIX: &str = "Warning: failed to inspect capability root ";
const SUFFIX: &str = ": No such file or directory (os error 2)";
/// A line that starts like the warning but runs past this without ending is not one: it goes out as it is.
const MAX_LINE: usize = 4096;

fn is_noise(line: &str) -> bool {
    line.trim_end_matches('\r')
        .strip_prefix(PREFIX)
        .and_then(|r| r.strip_suffix(SUFFIX))
        .is_some_and(|uri| uri.starts_with("file://") && !uri.contains(char::is_whitespace))
}

/// Could this start of a line (no newline yet) still be the warning?
fn may_be_noise(partial: &str) -> bool {
    partial.len() <= MAX_LINE && (PREFIX.starts_with(partial) || partial.starts_with(PREFIX))
}

/// One session's text stream with the warning lines taken out.
#[derive(Default)]
pub struct TextFilter {
    /// Text not yet let out: the start of a line that may still be the warning.
    held: String,
    /// The last text let out ended inside a line, so what follows up to the newline is not a line's start.
    mid_line: bool,
    /// A warning line was just dropped: the blank lines after it go with it.
    after_noise: bool,
    /// Lines dropped, for one debug line per stream.
    dropped: usize,
}

impl TextFilter {
    /// The text of `chunk` that may go out now.
    pub fn push(&mut self, chunk: &str) -> String {
        self.held.push_str(chunk);
        let mut out = String::new();
        loop {
            if self.held.is_empty() {
                break;
            }
            let newline = self.held.find('\n');
            if self.mid_line {
                let end = newline.map_or(self.held.len(), |i| i + 1);
                out.extend(self.held.drain(..end));
                self.mid_line = newline.is_none();
                continue;
            }
            let Some(i) = newline else {
                let blank_after_noise = self.after_noise && self.held.trim().is_empty();
                if blank_after_noise || may_be_noise(&self.held) {
                    break;
                }
                self.after_noise = false;
                self.mid_line = true;
                continue;
            };
            let line = &self.held[..i];
            if is_noise(line) {
                self.note_dropped();
                self.after_noise = true;
            } else if !(self.after_noise && line.trim().is_empty()) {
                self.after_noise = false;
                out.push_str(&self.held[..=i]);
            }
            self.held.drain(..=i);
        }
        out
    }

    /// The stream paused (another message came): what was held goes out unless it is a whole warning, and the next text
    /// starts a line.
    pub fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.held);
        let drop = is_noise(&rest) || (self.after_noise && rest.trim().is_empty());
        if is_noise(&rest) {
            self.note_dropped();
        }
        self.mid_line = false;
        self.after_noise = false;
        if drop { String::new() } else { rest }
    }

    fn note_dropped(&mut self) {
        if self.dropped == 0 {
            tracing::debug!(target: "agent", "dropping codex's capability-root warnings from the agent's text");
        }
        self.dropped += 1;
    }
}

/// The text of a chunk codex-acp sends: one text block.
fn chunk_text(msg: &Value) -> Option<(&str, &str)> {
    let p = &msg["params"];
    let u = &p["update"];
    if msg["method"] != "session/update"
        || u["sessionUpdate"] != "agent_message_chunk"
        || u["content"]["type"] != "text"
    {
        return None;
    }
    Some((p["sessionId"].as_str()?, u["content"]["text"].as_str()?))
}

/// The reader's filter: per session, over the raw JSON-RPC messages, in order.
#[derive(Default)]
pub struct Chunks {
    sessions: HashMap<String, TextFilter>,
}

impl Chunks {
    /// The messages to handle in place of `msg`, in order: held text another message released, then `msg` itself, with
    /// its text filtered (left out when nothing of it remains).
    pub fn pass(&mut self, mut msg: Value) -> Vec<Value> {
        let Some((sid, text)) = chunk_text(&msg) else {
            let mut out = self.drain();
            out.push(msg);
            return out;
        };
        let sid = sid.to_owned();
        let kept = self.sessions.entry(sid).or_default().push(text);
        if kept.is_empty() {
            return vec![];
        }
        msg["params"]["update"]["content"]["text"] = kept.into();
        vec![msg]
    }

    /// Every session's held text, as chunks of its own.
    pub fn drain(&mut self) -> Vec<Value> {
        let mut out = vec![];
        for (sid, f) in &mut self.sessions {
            let text = f.finish();
            if !text.is_empty() {
                out.push(json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}},
                }}));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W1: &str = "Warning: failed to inspect capability root file:///Volumes/Macos%201TB/kith/agents/personal/role/skills/learned/.agents/skills: No such file or directory (os error 2)";
    const W2: &str = "Warning: failed to inspect capability root file:///Users/k/Library/Mobile%20Documents/com~apple~CloudDocs/hq/.agents/skills: No such file or directory (os error 2)";

    fn run(chunks: &[&str]) -> String {
        let mut f = TextFilter::default();
        let mut out: String = chunks.iter().map(|c| f.push(c)).collect();
        out.push_str(&f.finish());
        out
    }

    /// Every way of cutting `text` in two gives the same result.
    fn every_split(text: &str, want: &str) {
        for (i, _) in text.char_indices() {
            assert_eq!(run(&[&text[..i], &text[i..]]), want, "split at {i}");
        }
    }

    #[test]
    fn the_warnings_go_and_the_reply_stays_across_chunks() {
        let text = format!("{W1}\n\n{W2}\n\nHi Kai, I'm here.\nSecond line.");
        assert_eq!(run(&[&text]), "Hi Kai, I'm here.\nSecond line.");
        every_split(&text, "Hi Kai, I'm here.\nSecond line.");
        // One character at a time.
        let chars: Vec<String> = text.chars().map(String::from).collect();
        let refs: Vec<&str> = chars.iter().map(String::as_str).collect();
        assert_eq!(run(&refs), "Hi Kai, I'm here.\nSecond line.");
    }

    #[test]
    fn a_message_of_only_warnings_is_empty_and_lets_nothing_out_early() {
        let mut f = TextFilter::default();
        assert_eq!(f.push(&format!("{W1}\n\n")), "");
        assert_eq!(f.push(&W2[..30]), "");
        assert_eq!(f.push(&W2[30..]), "");
        assert_eq!(f.finish(), "");
    }

    #[test]
    fn other_text_streams_without_waiting_for_its_newline() {
        let mut f = TextFilter::default();
        assert_eq!(f.push("Hel"), "Hel");
        assert_eq!(f.push("lo\nWarn"), "lo\n");
        assert_eq!(f.push("ed you"), "Warned you");
        assert_eq!(f.finish(), "");
    }

    #[test]
    fn only_that_exact_warning_is_dropped() {
        for kept in [
            "Warning: failed to inspect capability root file:///x/.agents/skills: Permission denied (os error 13)\n",
            "Warning: something else\n",
            "Note: Warning: failed to inspect capability root file:///x: No such file or directory (os error 2)\n",
            "Warning: failed to inspect capability root not a uri: No such file or directory (os error 2)\n",
            "Warning: failed to inspect capability root \n",
        ] {
            assert_eq!(run(&[kept]), kept);
        }
        // Mid-message too, with the blank line after it, and a final one without its newline.
        assert_eq!(run(&[&format!("A\n\n{W1}\n\nB\n{W2}")]), "A\n\nB\n");
    }

    fn chunk(sid: &str, text: &str) -> Value {
        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid,
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
    }

    fn texts(v: &[Value]) -> Vec<String> {
        v.iter()
            .map(|m| {
                m["params"]["update"]["content"]["text"]
                    .as_str()
                    .unwrap_or("-")
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn the_reader_drops_warning_chunks_and_releases_held_text_before_the_next_message() {
        let mut c = Chunks::default();
        assert!(c.pass(chunk("s", &format!("{W1}\n\n"))).is_empty());
        assert!(c.pass(chunk("s", "Warning: fail")).is_empty());
        // The turn's answer: the held text goes out first, as a chunk of its own.
        let out = c.pass(json!({"jsonrpc": "2.0", "id": 3, "result": {"stopReason": "end_turn"}}));
        assert_eq!(texts(&out), ["Warning: fail", "-"]);
        assert_eq!(out[1]["id"], 3);
        // The next turn starts a line again.
        assert_eq!(
            texts(&c.pass(chunk("s", &format!("{W2}\n\nDone")))),
            ["Done"]
        );
        // A thought or a chunk of another kind passes untouched.
        let thought = json!({"method": "session/update", "params": {"sessionId": "s",
            "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": W1}}}});
        assert_eq!(c.pass(thought.clone()), [thought]);
    }
}
