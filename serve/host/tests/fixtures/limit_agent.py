"""ACP agent that runs out of usage on cue, for the backup-account tests.

The account it runs as comes from KITH_BACKUP (the chain entry the stub kith launched; empty is the agent's main account:
`primary` when that is the default login, else its id from KITH_ACCOUNT_ID).
`limits.json` in the working folder maps an account (`primary`, `claude:work`, `codex`…) to how its next prompts fail:
`{"kind": "rate_limit", "resetsAt": <epoch seconds or null>, "via": "error" | "rejected" | "both"}`. `rejected` sends
Claude's `_claude/rateLimit` update with status `rejected` first, and then fails with no category at all; `both` does
that and fails with the category (a spent plan as Claude's adapter reports it); `error` alone is a throttle. A prompt
containing FILL95 answers, and reports the 5-hour window 97% used (resetting in 30 minutes). Every request is appended
to `requests.jsonl` with the account that got it and the process id. A session is named `<account>-s<n>`, with any `:` as
`-` (the core's lock key refuses one); with a file `uuid-ids` it is a UUID, logged to `sessions.jsonl` with its account.
`modes.json` sets the modes sessions report and what `session/set_mode` does (see `control`). Launched for Codex (KITH_PROVIDER), it answers as
codex-acp does: its sessions list modes, a model option and effort levels. While the file `die` names its account, a Codex
one exits instead of answering `session/set_config_option`.
"""
import json
import os
import sys
import time
import uuid

entry = os.environ.get("KITH_BACKUP", "")
# The agent's main account when it isn't the default login (`claude:home`): named as itself.
main = os.environ.get("KITH_ACCOUNT_ID", "claude")
account = entry or ("primary" if main in ("", "claude") else main)
sessions = 0
codex = os.environ.get("KITH_PROVIDER") == "codex"


def options():
    levels = [{"value": v} for v in ("low", "medium", "high", "xhigh", "max")]
    return [{"id": "model", "category": "model", "type": "select", "options": []},
            {"id": "reasoning_effort", "category": "thought_level", "type": "select", "options": levels}]


def control():
    """`modes.json`: {"load"|"new": the mode such a session reports, "refuse": set_mode is an error, "exit": the account whose process exits on it, "close": the agent can close sessions}."""
    try:
        with open("modes.json", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def session_answer(how):
    ids = ("read-only", "auto", "full-access") if codex else ("plan", "default", "acceptEdits", "auto", "bypassPermissions")
    modes = {"availableModes": [{"id": i} for i in ids], "currentModeId": control().get(how, "read-only" if codex else "default")}
    return {"modes": modes, "configOptions": options()} if codex else {"modes": modes}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(session, value, meta=None):
    if meta:
        value = {**value, "_meta": meta}
    send({"method": "session/update", "params": {"sessionId": session, "update": value}})


def limits():
    try:
        with open("limits.json", encoding="utf-8") as f:
            return json.load(f).get(account)
    except (OSError, ValueError):
        return None


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if "id" not in message or method is None:
        continue
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"account": account, "method": method, "params": params, "pid": os.getpid(),
                              "initialMode": os.environ.get("INITIAL_AGENT_MODE")}) + "\n")
    if method == "initialize":
        closes = {"close": {}} if control().get("close") else {}
        capabilities = {"loadSession": True, "sessionCapabilities": closes, "_meta": {"claudeCode": {}}}
        result = {"protocolVersion": 1, "agentCapabilities": capabilities}
        if codex:
            del capabilities["_meta"]
            result["agentInfo"] = {"name": "@agentclientprotocol/codex-acp", "version": "0"}
        send({"id": message["id"], "result": result})
    elif method == "session/new":
        sessions += 1
        made = f"{account.replace(':', '-')}-s{sessions}"
        if os.path.exists("uuid-ids"):
            # A real engine's ids (UUIDs). Which account made which is in `sessions.jsonl`.
            made = str(uuid.uuid4())
            with open("sessions.jsonl", "a", encoding="utf-8") as log:
                log.write(json.dumps({"account": account, "session": made}) + "\n")
        send({"id": message["id"], "result": {"sessionId": made, **session_answer("new")}})
    elif method == "session/set_mode" and control().get("exit") == account:
        sys.exit(1)
    elif method == "session/set_mode" and control().get("refuse"):
        send({"id": message["id"], "error": {"code": -32602, "message": "Invalid params"}})
    elif method == "session/load":
        send({"id": message["id"], "result": session_answer("load")})
    elif method == "session/set_config_option" and codex:
        if os.path.exists("die") and open("die", encoding="utf-8").read() == account:
            sys.exit(1)
        send({"id": message["id"], "result": {"configOptions": options()}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        text = " ".join(b.get("text", "") for b in params["prompt"])
        limit = limits()
        if limit:
            if "TOOL" in text:
                # It did something before the limit hit.
                # TOOLSTART: the call only began; TOOLFAIL: it failed. Either may have changed something.
                status = "failed" if "TOOLFAIL" in text else "in_progress" if "TOOLSTART" in text else "completed"
                update(sid, {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit", "kind": "edit",
                             "status": status})
            if limit.get("via") in ("rejected", "both"):
                info = {"status": "rejected", "rateLimitType": "five_hour", "resetsAt": limit.get("resetsAt")}
                update(sid, {"sessionUpdate": "usage_update", "used": 1, "size": 200000}, {"_claude/rateLimit": info})
                error = {"code": -32603, "message": "Internal error"}
                if limit["via"] == "both":
                    error["data"] = {"errorKind": limit["kind"]}
            else:
                data = {"errorKind": limit["kind"]}
                if limit.get("resetsAt"):
                    data["resetsAt"] = limit["resetsAt"]
                error = {"code": -32603, "message": "Internal error", "data": data}
            send({"id": message["id"], "error": error})
            continue
        if "FILL95" in text:
            info = {"status": "allowed_warning", "rateLimitType": "five_hour", "utilization": 0.97,
                    "resetsAt": int(time.time()) + 1800}
            update(sid, {"sessionUpdate": "usage_update", "used": 1, "size": 200000}, {"_claude/rateLimit": info})
        update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"answered by {account}"}})
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "result": {}})
