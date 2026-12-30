//! What the chat is told when a box refuses an agent's ask (`updates::gate` decides that it is refused; only the words
//! are chosen here). Everything in an ask is the agent's or a tool's text, so it is only ever shown: cut short, without
//! characters a reader can't see, and a command that may hold a secret is left out.

use crate::cards::resource;
use serde_json::{Value, json};

const COMMAND_MAX: usize = 120;
const HOST_MAX: usize = 100;
const SERVER_MAX: usize = 60;

/// Added when the refusal is what ends the turn.
const ENDED: &str = " That ended the reply.";

/// The first option of `kind` the ask offers.
pub(super) fn pick_by_kind<'a>(params: &'a Value, kind: &str) -> Option<&'a Value> {
    params["options"].as_array()?.iter().find(|o| o["kind"] == kind)
}

/// The refusals the chat has already heard in one turn: each different text is said once.
#[derive(Default)]
pub(super) struct Noted {
    /// The turn, and outside one the chat's latest turn.
    key: (Option<i64>, i64),
    texts: Vec<String>,
}

impl Noted {
    /// Whether `text` is new for `key`, recording it.
    pub(super) fn first(&mut self, key: (Option<i64>, i64), text: &str) -> bool {
        if self.key != key {
            self.key = key;
            self.texts.clear();
        }
        if self.texts.iter().any(|t| t == text) {
            return false;
        }
        self.texts.push(text.to_owned());
        true
    }
}

/// The notice for a refused ask. `kind` is the call's kind, `mcp_server` the MCP server of the tool call the ask is
/// about, when one was reported. codex-acp ends the turn when the reject option is `cancel` or there is none; any other
/// reject lets it go on.
pub(super) fn notice(params: &Value, kind: Option<&str>, mcp_server: Option<&str>, in_turn: bool) -> String {
    let mut text = refused(params, kind, mcp_server);
    if in_turn && pick_by_kind(params, "reject_once").is_none_or(|o| o["optionId"] == "cancel") {
        text.push_str(ENDED);
    }
    text
}

fn refused(params: &Value, kind: Option<&str>, mcp_server: Option<&str>) -> String {
    let tool = &params["toolCall"];
    let raw = &tool["rawInput"];
    if let Some(command) = command_line(&raw["command"]) {
        return command_refused(&command);
    }
    let host = tool["title"].as_str().and_then(|t| t.split_once(" network access to ")).map(|(_, host)| host);
    if kind == Some("execute")
        && let Some(host) = host
    {
        return match shown(host, HOST_MAX) {
            Some(host) => format!("Network access to {host} was refused: this agent's sandbox doesn't allow it."),
            None => "Network access was refused: this agent's sandbox doesn't allow it.".into(),
        };
    }
    if tool["name"] == "request_permissions" {
        return extra_permissions();
    }
    let elicitation = tool["toolCallId"].as_str().is_some_and(|id| id.starts_with("elicitation-"));
    if elicitation || raw["serverName"].is_string() {
        let server = server_name(raw["serverName"].as_str());
        return if raw["url"].is_string() {
            format!(
                "The sign-in from {server} was not opened: this agent's sandbox turns it down. A service can be \
                 connected in Extensions instead."
            )
        } else {
            question(&server)
        };
    }
    if !raw["additionalPermissions"].is_null() {
        return extra_permissions();
    }
    // A form tied to a pending MCP call carries the call's id and no server of its own.
    if let Some(server) = mcp_server {
        return question(&server_name(Some(server)));
    }
    "A request from this agent was refused: its sandbox doesn't allow it.".into()
}

fn extra_permissions() -> String {
    "A request for extra permissions was refused: this agent stays within its sandbox.".into()
}

fn question(server: &str) -> String {
    format!("A question from {server} was refused: this agent's sandbox turns it down.")
}

fn server_name(name: Option<&str>) -> String {
    name.and_then(|n| shown(n, SERVER_MAX)).unwrap_or_else(|| "a connected tool".into())
}

/// The command as one line, without the shell codex wraps it in (`/bin/zsh -lc <script>`).
fn command_line(command: &Value) -> Option<String> {
    if let Some(line) = command.as_str() {
        return Some(line.to_owned());
    }
    let words: Vec<&str> = command.as_array()?.iter().filter_map(Value::as_str).collect();
    Some(match words[..] {
        [shell, "-lc" | "-c", script] if shell.ends_with("sh") => script.to_owned(),
        _ => words.join(" "),
    })
}

fn command_refused(command: &str) -> String {
    const REFUSED: &str = "was refused because it asked to run outside this agent's sandbox. It was not run.";
    // What is typed into a process already running is not a command of its own.
    if command.starts_with("write_stdin ") {
        return "Typing into a running terminal was refused because it asked to run outside this agent's sandbox."
            .into();
    }
    let clean = visible(command);
    if may_hold_secret(command) || may_hold_secret(&clean) {
        return format!("A command {REFUSED} Its text is left out because it may contain a secret.");
    }
    match cut(&clean, COMMAND_MAX) {
        Some(command) => format!("The command “{command}” {REFUSED}"),
        None => format!("A command {REFUSED}"),
    }
}

/// Whether the text names a secret file or looks like it holds a key, password or card number.
fn may_hold_secret(text: &str) -> bool {
    let input = json!({"command": text});
    resource::classify("Bash", &input, &resource::roots()) == resource::Classified::Never
        || kith_kernel::launch::pyport::redact(text) != text
}

/// One line, without what a reader can't see and could be misled by (as `cards::starter` does for names).
fn visible(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
                | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
                | '\u{e0000}'..='\u{e007f}')
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_owned()
}

/// `text` cut to `max` characters; `None` when nothing is left.
fn cut(text: &str, max: usize) -> Option<String> {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    Some(out).filter(|t| !t.is_empty())
}

/// A host or server name fit to show; `None` when nothing is left or it may hold a secret.
fn shown(text: &str, max: usize) -> Option<String> {
    let clean = visible(text);
    if may_hold_secret(&clean) {
        return None;
    }
    cut(&clean, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(call: Value, reject: &str) -> Value {
        let mut ask = json!({"options": [{"optionId": reject, "kind": "reject_once"}]});
        ask["toolCall"] = call;
        ask
    }

    /// The notice of an ask whose turn goes on.
    fn said(call: Value, kind: Option<&str>) -> String {
        notice(&ask(call, "decline"), kind, None, true)
    }

    fn run(command: &Value) -> String {
        said(json!({"toolCallId": "c", "rawInput": {"command": command}}), Some("execute"))
    }

    const RAN_NOT: &str = "was refused because it asked to run outside this agent's sandbox. It was not run.";

    #[test]
    fn a_refused_command_is_named() {
        let ls = format!("The command “ls /tmp” {RAN_NOT}");
        assert_eq!(run(&json!("ls /tmp")), ls);
        assert_eq!(run(&json!(["/bin/zsh", "-lc", "ls /tmp"])), ls);
        assert_eq!(run(&json!(["ls", "/tmp"])), ls);
        // One that also asks for more permissions is still a command.
        let extra = json!({"toolCallId": "c", "rawInput": {"command": "ls /tmp", "additionalPermissions": {}}});
        assert_eq!(said(extra, Some("execute")), ls);
    }

    #[test]
    fn a_commands_text_is_one_short_line_without_hidden_characters() {
        assert_eq!(run(&json!("echo  a\n\u{202e}b\u{200b}\u{7}")), format!("The command “echo a b” {RAN_NOT}"));
        let long = "x".repeat(200);
        assert_eq!(run(&json!(long)), format!("The command “{}…” {RAN_NOT}", "x".repeat(120)));
        assert_eq!(run(&json!("\u{200b}")), format!("A command {RAN_NOT}"));
    }

    #[test]
    fn a_command_that_may_hold_a_secret_is_left_out() {
        let secret = resource::roots().kith[0].join("secrets/env");
        for command in [
            format!("cat {}", secret.display()),
            "curl -H 'Authorization: Bearer abcdef1234567890'".into(),
            "export API_KEY=hunter2hunter2".into(),
            // A key split by a hidden character is one again once the character is gone.
            "echo sk-abcdef\u{200b}123456789".into(),
        ] {
            assert_eq!(
                run(&json!(command)),
                format!("A command {RAN_NOT} Its text is left out because it may contain a secret."),
                "{command}"
            );
        }
    }

    #[test]
    fn an_ask_that_is_no_command_never_says_command() {
        let server = |url: bool| {
            let mut call = json!({"toolCallId": "elicitation-1", "rawInput": {"serverName": "calendar"}});
            if url {
                call["rawInput"]["url"] = "https://example.com/signin".into();
            }
            call
        };
        let cases = [
            (
                said(server(true), Some("other")),
                "The sign-in from calendar was not opened: this agent's sandbox turns it down. A service can be \
                 connected in Extensions instead.",
            ),
            (
                said(server(false), Some("other")),
                "A question from calendar was refused: this agent's sandbox turns it down.",
            ),
            (
                said(json!({"toolCallId": "elicitation-2", "rawInput": {}}), None),
                "A question from a connected tool was refused: this agent's sandbox turns it down.",
            ),
            (
                notice(&ask(json!({"toolCallId": "c"}), "decline"), None, Some("calendar"), true),
                "A question from calendar was refused: this agent's sandbox turns it down.",
            ),
            (
                said(json!({"toolCallId": "c", "name": "request_permissions"}), Some("other")),
                "A request for extra permissions was refused: this agent stays within its sandbox.",
            ),
            (
                said(json!({"toolCallId": "c", "rawInput": {"additionalPermissions": {}}}), Some("other")),
                "A request for extra permissions was refused: this agent stays within its sandbox.",
            ),
            (
                said(json!({"toolCallId": "c", "title": "Allow network access to example.com"}), Some("execute")),
                "Network access to example.com was refused: this agent's sandbox doesn't allow it.",
            ),
            (
                said(json!({"toolCallId": "c", "title": "Allow network access to "}), Some("execute")),
                "Network access was refused: this agent's sandbox doesn't allow it.",
            ),
            (
                said(json!({"toolCallId": "c"}), Some("fetch")),
                "A request from this agent was refused: its sandbox doesn't allow it.",
            ),
        ];
        for (said, wanted) in cases {
            assert_eq!(said, wanted);
            assert!(!said.to_lowercase().contains("command"), "{said}");
        }
    }

    #[test]
    fn typing_into_a_terminal_is_said_as_that() {
        assert_eq!(
            run(&json!("write_stdin session 3: y")),
            "Typing into a running terminal was refused because it asked to run outside this agent's sandbox."
        );
    }

    #[test]
    fn the_end_of_the_turn_is_said_only_when_the_refusal_ends_it() {
        let call = json!({"toolCallId": "c", "rawInput": {"command": "ls"}});
        for (params, in_turn, ends) in [
            (ask(call.clone(), "cancel"), true, true),
            (json!({"toolCall": call, "options": []}), true, true),
            (ask(call.clone(), "decline"), true, false),
            (ask(call.clone(), "reject"), true, false),
            (ask(call.clone(), "cancel"), false, false),
        ] {
            let said = notice(&params, Some("execute"), None, in_turn);
            assert_eq!(said.ends_with(" That ended the reply."), ends, "{said}");
        }
    }

    #[test]
    fn each_different_refusal_is_said_once_a_turn() {
        let mut noted = Noted::default();
        assert!(noted.first((Some(1), 0), "a"));
        assert!(!noted.first((Some(1), 0), "a"));
        assert!(noted.first((Some(1), 0), "b"));
        assert!(noted.first((Some(2), 0), "a"));
        // Outside a turn too.
        assert!(noted.first((None, 2), "a"));
        assert!(!noted.first((None, 2), "a"));
    }
}
