//! `kith kernel toolfence`: the `PreToolUse` hook that lets a run that is not the owner's call only a fixed list of tools.
//! Such a run uses the owner's Claude login, so a built-in tool nobody thought about (artifacts, cloud tasks, his other
//! sessions, anything a later Claude Code adds) reaches his account: the list says what passes and everything else is
//! refused. It has no matcher, so it sees every call, and takes no arguments. The hook JSON comes on stdin; the output is a
//! deny decision (one JSON line) or nothing. `kernel/lib/kith_toolfence.py` is the same rule for the bash launcher.

use std::net::IpAddr;

use serde_json::Value;

use crate::readfence::deny;
use crate::webfence;

const COULD_NOT_RUN: &str = "the tool check could not run, so this call is refused";
/// Follows the tool's name in a refusal. The second sentence: a model told "no" may still say it arranged the thing.
const REFUSAL: &str = " is not available in this run. Do not tell the person that a reminder, a schedule, a page or a message to someone else was set up with it.";

/// The built-in tools such a run may call. `Agent` and `Task` are not here: [`run`] looks at their input. The two resource
/// tools pass only for a server Kith gave the run.
pub const ALLOWED: &[&str] = &[
    "AskUserQuestion",
    "Bash",
    "BashOutput",
    "KillShell",
    "Edit",
    "MultiEdit",
    "EnterPlanMode",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "LS",
    "ListMcpResourcesTool",
    "ReadMcpResourceTool",
    "NotebookEdit",
    "NotebookRead",
    "Read",
    "ReportFindings",
    "Skill",
    "StructuredOutput",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskUpdate",
    "TaskOutput",
    "TaskStop",
    "TodoWrite",
    "ToolSearch",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// Bare names for a guest's `permissions.deny`, so the model is not offered them. This only hides: the hook enforces.
pub const HIDDEN: &[&str] = &[
    "Artifact",
    "ArtifactData",
    "ArtifactComments",
    "RemoteTrigger",
    "ListAgents",
    "SendMessage",
    "PushNotification",
    "SavePlugin",
    "CronCreate",
    "CronDelete",
    "CronList",
    "ScheduleWakeup",
    "Workflow",
    "Monitor",
    "EnterWorktree",
    "ExitWorktree",
];

/// Whether `server` is one a Claude Code plugin or Claude Code itself registers, not one Kith gives a run. A resource call
/// names it as configured (`plugin:a:b`, `claude.ai Gmail`), a tool's name with every other character as `_`.
fn is_account_server(server: &str) -> bool {
    let name: String = server
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .collect();
    name.starts_with("claude")
        || name.starts_with("plugin_")
        || name == "computer-use"
        || name == "ide"
}

fn allowed(tool: &str, input: Option<&Value>) -> bool {
    // The servers Kith gives a run pass without being listed (the host adds some after the launch). Strict MCP config does
    // not keep out what a Claude Code plugin or Claude Code itself registers, so those are refused by their server's name.
    if let Some(rest) = tool.strip_prefix("mcp__") {
        return !is_account_server(rest.split("__").next().unwrap_or(rest));
    }
    // A server's resources follow the same rule. Without a server a list covers every one, those too: refused.
    if tool == "ListMcpResourcesTool" || tool == "ReadMcpResourceTool" {
        return input
            .and_then(|i| i.get("server"))
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty() && !is_account_server(s));
    }
    // A subagent's own calls come through this hook again; "remote" would start a cloud session on the owner's account.
    if tool == "Agent" || tool == "Task" {
        return input.and_then(Value::as_object).is_some_and(|i| {
            matches!(i.get("isolation"), None | Some(Value::Null))
                || i.get("isolation").and_then(Value::as_str) == Some("worktree")
        });
    }
    ALLOWED.contains(&tool)
}

/// The hook JSON on stdin; the output is a deny decision (one JSON line) or nothing.
pub fn run(stdin: &[u8]) -> String {
    run_with(stdin, &webfence::system)
}

/// [`run`] with the name lookup of the web fence given by the caller, so a test never does a real one.
pub fn run_with(stdin: &[u8], resolve: &dyn Fn(&str) -> Option<Vec<IpAddr>>) -> String {
    let payload: Option<Value> = serde_json::from_slice(stdin).ok();
    let call = payload.as_ref().and_then(Value::as_object);
    let Some((call, tool)) = call.and_then(|c| {
        let tool = c.get("tool_name")?.as_str()?;
        (!tool.is_empty()).then_some((c, tool))
    }) else {
        return deny(COULD_NOT_RUN);
    };
    let input = call.get("tool_input");
    if !allowed(tool, input) {
        deny(&format!("{tool}{REFUSAL}"))
    } else if tool == "WebFetch" && !webfence::allowed(input, resolve) {
        // A listed tool, but it fetches outside the sandbox: its address is judged too.
        deny(webfence::REFUSAL)
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::run;

    fn call(tool: &str, input: &Value) -> String {
        run(json!({"tool_name": tool, "tool_input": input})
            .to_string()
            .as_bytes())
    }

    fn denied(out: &str) -> bool {
        out.contains("\"permissionDecision\": \"deny\"")
    }

    #[test]
    fn listed_names_pass() {
        for t in [
            "AskUserQuestion",
            "Bash",
            "BashOutput",
            "KillShell",
            "Edit",
            "MultiEdit",
            "EnterPlanMode",
            "ExitPlanMode",
            "Glob",
            "Grep",
            "LS",
            "ListMcpResourcesTool",
            "ReadMcpResourceTool",
            "NotebookEdit",
            "NotebookRead",
            "Read",
            "ReportFindings",
            "Skill",
            "StructuredOutput",
            "TaskCreate",
            "TaskGet",
            "TaskList",
            "TaskUpdate",
            "TaskOutput",
            "TaskStop",
            "TodoWrite",
            "ToolSearch",
            "WebFetch",
            "WebSearch",
            "Write",
        ] {
            // WebFetch passes only with a public address, the resource tools only with a server of the run's own.
            let input = json!({"url": "https://1.1.1.1/", "server": "kithpermit"});
            assert_eq!(call(t, &input), "", "{t}");
        }
    }

    #[test]
    fn other_names_are_refused() {
        for t in [
            "Artifact",
            "ArtifactData",
            "ArtifactComments",
            "RemoteTrigger",
            "ListAgents",
            "SendMessage",
            "PushNotification",
            "SavePlugin",
            "CronCreate",
            "CronDelete",
            "CronList",
            "ScheduleWakeup",
            "Workflow",
            "Monitor",
            "EnterWorktree",
            "ExitWorktree",
            "BrandNewTool",
            "bash",
            "mcp__claude_ai_Gmail__search_threads",
            "mcp__Claude_Browser__navigate",
            "mcp__claude-in-chrome__navigate",
            "mcp__plugin_jev-browser_jev-browser__browser_open",
            "mcp__computer-use__screenshot",
            "mcp__IDE__executeCode",
        ] {
            let out = call(t, &json!({}));
            assert!(denied(&out), "{t}: {out}");
            assert!(out.contains(t), "{t}: {out}");
        }
    }

    #[test]
    fn a_runs_own_mcp_servers_pass() {
        for t in [
            "mcp__kithpermit__request_access",
            "mcp__kithpermit__routine_add",
            "mcp__kithpermit__routines",
            "mcp__kithpermit__routine_remove",
            "mcp__kith__invoke",
            "mcp__kith-files__send",
            "mcp__ideas__add",
        ] {
            assert_eq!(call(t, &json!({})), "", "{t}");
        }
    }

    #[test]
    fn a_resource_call_follows_its_servers_name() {
        for t in ["ListMcpResourcesTool", "ReadMcpResourceTool"] {
            for own in ["kithpermit", "kith-files", "ideas"] {
                assert_eq!(
                    call(t, &json!({"server": own, "uri": "x://y"})),
                    "",
                    "{t} {own}"
                );
            }
            // The name as configured, not as a tool's name spells it; and as a tool's name does.
            for account in [
                "plugin:jev-browser:jev-browser",
                "plugin_jev-browser_jev-browser",
                "claude.ai Gmail",
                "Claude_Browser",
                "claude-in-chrome",
                "computer-use",
                "IDE",
            ] {
                let out = call(t, &json!({"server": account, "uri": "x://y"}));
                assert!(denied(&out), "{t} {account}: {out}");
            }
            // Without a server a list covers every server, those too.
            for input in [
                json!({}),
                json!(null),
                json!("x"),
                json!({"server": null}),
                json!({"server": ""}),
                json!({"server": 1}),
            ] {
                assert!(denied(&call(t, &input)), "{t} {input}");
            }
        }
    }

    #[test]
    fn a_subagent_stays_local() {
        for t in ["Agent", "Task"] {
            assert_eq!(call(t, &json!({"prompt": "x"})), "", "{t}");
            assert_eq!(call(t, &json!({"isolation": null})), "", "{t}");
            assert_eq!(call(t, &json!({"isolation": "worktree"})), "", "{t}");
            assert!(denied(&call(t, &json!({"isolation": "remote"}))), "{t}");
            assert!(denied(&call(t, &json!({"isolation": 1}))), "{t}");
            assert!(denied(&call(t, &json!("x"))), "{t}");
        }
    }

    #[test]
    fn an_unreadable_payload_is_refused() {
        for p in [
            "",
            "[]",
            "{}",
            "nope",
            "{\"tool_name\":\"Read\"",
            "{\"tool_name\":\"\"}",
            "{\"tool_name\":7}",
            "null",
        ] {
            assert!(denied(&run(p.as_bytes())), "{p:?}");
        }
    }
}
