//! `team`: `kith team goal|hand|more|drop|done|ask-kai|show|track`, a room lead's verbs for working a goal with the room's other
//! agents. Each verb is one line on the owner's run socket (`KITH_ASK_TOKEN`, `KITH_ASK_SOCKET`; never the guest pair), like
//! `feed-post`. The host judges everything from the run's token (whose room, whether it leads it, what is open), so nothing here
//! is authority: this only shapes the arguments and prints the reply.

use super::host::call_host_ask;
use super::{Env, Out};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::time::Duration;

const CALL_S: u64 = 30;

const NO_LEAD: &str = "kith team runs only in a team lead's room turn";

const USAGE: &str = "usage: kith team goal \"TITLE\" [-p PROJECT]\n       kith team hand MEMBER \"TITLE\" -- BRIEF...   (BRIEF - reads stdin)\n       kith team more ITEM -- TEXT...   (TEXT - reads stdin)\n       kith team drop ITEM\n       kith team done \"OUTCOME\"\n       kith team ask-kai \"QUESTION\"\n       kith team show [--json]\n       kith team track ITEM --pr OWNER/REPO#N  \n       (--json on any verb prints the host's reply)\n";

/// One verb as the host's method and line.
#[derive(Debug, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub body: Map<String, Value>,
    pub json: bool,
}

fn obj(pairs: &[(&str, &str)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), json!(v)))
        .collect()
}

fn text(s: &str, what: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        Err(format!("{what} is empty"))
    } else {
        Ok(s.to_owned())
    }
}

/// The words after `--` as one text; a lone `-` reads stdin.
fn rest_text(words: &[&str], stdin: &mut dyn Read, what: &str) -> Result<String, String> {
    if words == ["-"] {
        let mut s = String::new();
        stdin
            .read_to_string(&mut s)
            .map_err(|e| format!("cannot read {what} from stdin: {e}"))?;
        return text(&s, what);
    }
    text(&words.join(" "), what)
}

/// The command line as a call, or what is wrong with it.
pub fn parse(args: &[&str], stdin: &mut dyn Read) -> Result<Call, String> {
    // The words after a bare `--` are free text, not flags.
    let (head, tail) = match args.iter().position(|a| *a == "--") {
        Some(i) => (&args[..i], Some(&args[i + 1..])),
        None => (args, None),
    };
    let json = head.contains(&"--json");
    let head: Vec<&str> = head.iter().copied().filter(|a| *a != "--json").collect();
    let call = |method, body| Ok(Call { method, body, json });
    match (head.as_slice(), tail) {
        (["goal", title], None) => call("teamGoal", obj(&[("title", &text(title, "title")?)])),
        (["goal", title, "-p" | "--project", project], None) => call(
            "teamGoal",
            obj(&[
                ("title", &text(title, "title")?),
                ("project", &text(project, "project")?),
            ]),
        ),
        (["hand", member, title], Some(brief)) => call(
            "teamHand",
            obj(&[
                ("member", &text(member, "member")?),
                ("title", &text(title, "title")?),
                ("brief", &rest_text(brief, stdin, "brief")?),
            ]),
        ),
        (["more", item], Some(words)) => call(
            "teamMore",
            obj(&[
                ("item", &text(item, "item")?),
                ("text", &rest_text(words, stdin, "text")?),
            ]),
        ),
        (["drop", item], None) => call("teamDrop", obj(&[("item", &text(item, "item")?)])),
        (["done", outcome], None) => {
            call("teamDone", obj(&[("outcome", &text(outcome, "outcome")?)]))
        }
        (["ask-kai", question], None) => call(
            "teamAskKai",
            obj(&[("question", &text(question, "question")?)]),
        ),
        (["show"], None) => call("teamShow", Map::new()),
        (["track", item, "--pr", pr], None) => call(
            "teamTrack",
            obj(&[("item", &text(item, "item")?), ("pr", &text(pr, "pr")?)]),
        ),
        (["hand" | "more", ..], _) => Err(
            "give MEMBER/ITEM, a title for hand, then the text after `--` (or `-` to read stdin)"
                .to_owned(),
        ),
        ([], _) => Err("which verb?".to_owned()),
        ([verb, ..], _) => Err(format!("cannot read `{verb}` with these arguments")),
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// `show` without `--json`: the goal line, one line per item, then the owner's unanswered lines.
pub fn table(reply: &Map<String, Value>) -> String {
    let goal = reply.get("goal").unwrap_or(&Value::Null);
    let project = match s(goal, "project") {
        "" => String::new(),
        p => format!(" ({p})"),
    };
    let mut out = format!(
        "goal {} [{}] {}{project}\n",
        s(goal, "id"),
        s(goal, "state"),
        s(goal, "title")
    );
    for it in reply
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let first = s(it, "result").lines().next().unwrap_or("");
        let result = if first.is_empty() {
            String::new()
        } else {
            format!(" -> {first}")
        };
        let pr = it
            .get("pr")
            .filter(|p| !p.is_null())
            .map_or(String::new(), |p| {
                format!(" [{} {}]", s(p, "state"), s(p, "ref"))
            });
        out.push_str(&format!(
            "  {} {} {} {}{pr}{result}\n",
            s(it, "id"),
            s(it, "member"),
            s(it, "state"),
            s(it, "title"),
        ));
    }
    let lines = reply
        .get("kaiLines")
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty());
    if let Some(lines) = lines {
        out.push_str("The owner's unanswered lines:\n");
        for l in lines {
            let seq = l.get("seq").map(ToString::to_string).unwrap_or_default();
            out.push_str(&format!("  {seq} {}\n", s(l, "text")));
        }
    }
    out
}

/// A short line for a verb that is not `show`.
fn short(method: &str, reply: &Map<String, Value>) -> String {
    let field = |k: &str, f: &str| reply.get(k).map_or("", |v| s(v, f));
    match method {
        "teamGoal" => format!(
            "goal {} opened (thread {})",
            field("goal", "id"),
            field("goal", "thread")
        ),
        "teamHand" => format!(
            "item {} handed (ask {})",
            field("item", "id"),
            field("item", "ask")
        ),
        "teamMore" => format!(
            "item {} sent more (ask {})",
            field("item", "id"),
            field("item", "ask")
        ),
        "teamDrop" => format!("item {} dropped", field("item", "id")),
        "teamDone" => format!("goal {} {}", field("goal", "id"), field("goal", "state")),
        "teamAskKai" => format!("goal {} asked the owner", field("goal", "id")),
        "teamTrack" => format!(
            "item {} tracks {}",
            field("item", "id"),
            field("item", "pr")
        ),
        _ => "ok".to_owned(),
    }
}

fn fail(msg: &str) -> Out {
    Out {
        stdout: String::new(),
        stderr: format!("{msg}\n"),
        code: 1,
    }
}

/// `team VERB ...`: prints the host's answer, exits 1 when the host refuses or there is no host.
pub fn cli(args: &[&str], env: &Env, stdin: &mut dyn Read) -> Out {
    let call = match parse(args, stdin) {
        Ok(c) => c,
        Err(why) => {
            return Out {
                stderr: format!("kith team: {why}\n{USAGE}"),
                code: 2,
                ..Out::default()
            };
        }
    };
    let Some(reply) = call_host_ask(env, call.method, &call.body, Duration::from_secs(CALL_S))
    else {
        return fail(NO_LEAD);
    };
    // A refusal is `ok: false` or an `error`, the same shape `feedPost` answers with.
    if reply.get("ok") == Some(&Value::Bool(false)) || reply.contains_key("error") {
        return fail(&super::access::said(
            &reply,
            "The host refused; nothing changed.",
        ));
    }
    let shown = if call.json {
        crate::secrets::pyjson::dumps(&Value::Object(reply))
    } else if call.method == "teamShow" {
        table(&reply).trim_end().to_owned()
    } else {
        short(call.method, &reply)
    };
    Out {
        stdout: format!("{shown}\n"),
        ..Out::default()
    }
}
