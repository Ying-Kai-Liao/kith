//! `kith kernel toolfence`: the `PreToolUse` hook that lets a run that is not the owner's call only a fixed list of tools.
//! `kernel/lib/kith_toolfence.py` is the same rule for the bash launcher.

/// The hook JSON on stdin; the output is a deny decision (one JSON line) or nothing.
pub fn run(_stdin: &[u8]) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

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
            assert_eq!(call(t, &json!({})), "", "{t}");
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
        ] {
            let out = call(t, &json!({}));
            assert!(denied(&out), "{t}: {out}");
            assert!(out.contains(t), "{t}: {out}");
        }
    }

    #[test]
    fn a_runs_own_mcp_servers_pass() {
        assert_eq!(call("mcp__kithpermit__request_access", &json!({})), "");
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
