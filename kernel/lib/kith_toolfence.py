#!/usr/bin/env python3
"""kith_toolfence.py — the PreToolUse hook that lets a run that is not the owner's call only a fixed list of tools.

  kith_toolfence.py            the hook JSON on stdin; prints a deny decision, or nothing
  kith_toolfence.py --hidden   the tool names a guest's permissions.deny lists, one a line

Such a run uses the owner's Claude login, so a built-in tool nobody thought about reaches his account: the list says what
passes and everything else is refused. The same rule as core/kernel/src/toolfence.rs (`kith kernel toolfence`).
Fails closed: a payload that cannot be read is refused.
"""
import json
import os
import re
import sys

# -I leaves the script's folder off the path.
sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
import kith_webfence  # noqa: E402

# The built-in tools such a run may call. Agent and Task are not here: allowed() looks at their input. The two resource
# tools pass only for a server Kith gave the run.
ALLOWED = frozenset("""AskUserQuestion Bash BashOutput KillShell Edit MultiEdit EnterPlanMode ExitPlanMode Glob Grep LS
ListMcpResourcesTool ReadMcpResourceTool NotebookEdit NotebookRead Read ReportFindings Skill StructuredOutput TaskCreate
TaskGet TaskList TaskUpdate TaskOutput TaskStop TodoWrite ToolSearch WebFetch WebSearch Write""".split())

# Bare names for a guest's permissions.deny, so the model is not offered them. This only hides: the hook enforces.
HIDDEN = """Artifact ArtifactData ArtifactComments RemoteTrigger ListAgents SendMessage PushNotification SavePlugin
CronCreate CronDelete CronList ScheduleWakeup Workflow Monitor EnterWorktree ExitWorktree""".split()

COULD_NOT_RUN = "the tool check could not run, so this call is refused"
# Follows the tool's name. The second sentence: a model told "no" may still say it arranged the thing.
REFUSAL = (" is not available in this run. Do not tell the person that a reminder, a schedule, a page or a message to "
           "someone else was set up with it.")


def deny(why):
    return {"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny",
                                   "permissionDecisionReason": why}}


def is_account_server(server):
    """One a Claude Code plugin or Claude Code itself registers, not one Kith gives a run. A resource call names it as
    configured (`plugin:a:b`, `claude.ai Gmail`), a tool's name with every other character as `_`."""
    name = re.sub(r"[^a-zA-Z0-9_-]", "_", server).lower()
    return name.startswith(("claude", "plugin_")) or name in ("computer-use", "ide")


def allowed(tool, given):
    # The servers Kith gives a run pass. Strict MCP config does not keep out what a Claude Code plugin or Claude Code
    # itself registers, so those are refused by their server's name.
    if tool.startswith("mcp__"):
        return not is_account_server(tool[len("mcp__"):].split("__")[0])
    # A server's resources follow the same rule. Without a server a list covers every one, those too: refused.
    if tool in ("ListMcpResourcesTool", "ReadMcpResourceTool"):
        server = given.get("server") if isinstance(given, dict) else None
        return isinstance(server, str) and server != "" and not is_account_server(server)
    # A subagent's own calls come through this hook again; "remote" would start a cloud session on the owner's account.
    if tool in ("Agent", "Task"):
        return isinstance(given, dict) and given.get("isolation") in (None, "worktree")
    return tool in ALLOWED


def check(payload, resolve=kith_webfence.system):
    tool = payload.get("tool_name") if isinstance(payload, dict) else None
    if not isinstance(tool, str) or not tool:
        return deny(COULD_NOT_RUN)
    given = payload.get("tool_input")
    if not allowed(tool, given):
        return deny(tool + REFUSAL)
    # A listed tool, but it fetches outside the sandbox: its address is judged too.
    if tool == "WebFetch" and not kith_webfence.allowed(given, resolve):
        return deny(kith_webfence.REFUSAL)
    return None


def main(argv):
    if argv == ["--hidden"]:
        print("\n".join(HIDDEN))
        return
    try:
        decision = check(json.loads(sys.stdin.buffer.read().decode("utf-8")))
    except (OSError, ValueError, RecursionError):
        decision = deny(COULD_NOT_RUN)
    if decision:
        print(json.dumps(decision))


if __name__ == "__main__":
    main(sys.argv[1:])
