"""Deterministic ACP agent for the Writer-mode actor tests (agent/bot/writer_tests.rs); no provider or network access.

One session per folder, named after it (`sess-<folder>`), so a test can seed the core's claim for the conversation before the agent
exists. A prompt says what to do: HANG waits for session/cancel, DIE exits at once (a process killed under its turn), FAIL answers with an
error that names a path, WAKE answers
and then writes by itself half a second later (the agent waking itself), STUBBORN ignores cancel, SLOW answers after two seconds, QUIET answers `(pass)` (a
room member with nothing to add: the room's round ends there, where an echo would start the next round until the budget is spent),
anything else is echoed.

A folder with a file `wider-load` (or `wider-new`) reports a loaded (or new) session in the mode the file names (empty: bypass;
`none`: no mode), and refuses `session/set_mode`; with `hang-mode` it never answers it. With `can-close` the agent closes sessions (noted in closes.jsonl), or with `fail-close` says no. `fail-new` refuses the next `session/new`.
What was done to which session is in events.jsonl. All of that holds for a `codex` process too (below), by Codex's mode names
(the widest is `agent-full-access`).

A `codex` process reports and takes modes as the installed codex-acp 2.16.1 does: `read-only`, `workspace-write`, `agent`,
`agent-full-access`; a session starts in the one `INITIAL_AGENT_MODE` names, else in `agent`; `session/set_mode` takes those
four and no other id. Not modelled: without that variable the adapter loads a session in the mode it ended in. The host names
the variable whenever it has a mode for Codex. The next paragraph is about a Claude process only.

`five-modes` makes it report modes as the Claude adapter does and accept `session/set_mode` (noted in set-modes.jsonl);
`hold-new` holds `session/new` until the file goes; with `linger` the process outlives its input.

A folder with a file `hang-once` holds the next prompt as HANG does, after one thought chunk (the host then knows the
prompt arrived). With `hang-silent-once` it holds it without a sign.

A folder with a file `limit-once` answers its next prompt as an account out of usage would (and removes the file).

A folder with a file `refuse-start` refuses `initialize` with the file's text as the error.

The engine a process runs as is the launch's `KITH_PROVIDER` (`codex`, else Claude), and its backup entry `KITH_BACKUP`: a process of the
`codex` engine names its sessions `codex-...`, loads only those, and a Claude one loads only the others (a real engine cannot load
another's session: "Resource not found"). Every `session/new`, `session/load` and `session/prompt` is appended to `calls.jsonl`
with the engine, the entry, the process id and whether the request carried Claude's `_meta` (a Codex one takes ACP's own parameters).
The stand-in kernel of the cross-engine tests (`kernel_engines.py`) is what puts those variables in a launch; the plain one puts none.

A folder with a file `strict-load` holds the agent to a real engine's rule: a session has a transcript only once it was prompted, and
`session/load` of one without is "Resource not found". Its `session/new` answers `sess-<folder>` first and `sess-<folder>-<n>` after.
"""

import json
import os
import sys
import threading
import time

lock = threading.Lock()
cancel = threading.Event()
folder = os.path.basename(os.getcwd())
engine = "codex" if os.environ.get("KITH_PROVIDER") == "codex" else "claude"
backup = os.environ.get("KITH_BACKUP") or None
# Only a codex process names its sessions apart from the rest, so a test that never launches one sees the same ids as before.
sid = ("codex-" if engine == "codex" else "") + "sess-" + folder


def note(method, m):
    with open("calls.jsonl", "a") as log:
        log.write(json.dumps({"method": method, "engine": engine, "backup": backup, "pid": os.getpid(),
                              "session": m["params"].get("sessionId"), "meta": "_meta" in m["params"]}) + "\n")


def send(value):
    with lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


# codex-acp 2.16.1's modes (its `AgentMode`), narrow to wide, and the one a session starts in.
CODEX_MODES = ["read-only", "workspace-write", "agent", "agent-full-access"]
CODEX_START = os.environ.get("INITIAL_AGENT_MODE") if os.environ.get("INITIAL_AGENT_MODE") in CODEX_MODES else "agent"


def modes(which):
    """The mode a session reports: what its engine starts in (Claude: `default`, what the stand-in kernel asks for), or what
    the file `which` says."""
    # As the Claude adapter: whatever was asked, a session says `auto`, offers all five and takes any of them.
    five = os.path.exists("five-modes")
    if engine == "codex":
        now, offered, widest = CODEX_START, CODEX_MODES, CODEX_MODES[-1]
    else:
        now, widest = "auto" if five else "default", "bypassPermissions"
        offered = ["default", "acceptEdits", "plan", "auto", widest] if five else ["default", widest]
    if os.path.exists(which):
        with open(which) as named:
            now = named.read().strip() or widest
    if now == "none":
        return None
    return {"currentModeId": now, "availableModes": [{"id": m} for m in offered]}


def chunk(session, text):
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})


def event(what, session):
    """What was done to which session, in order."""
    with open("events.jsonl", "a") as log:
        log.write(json.dumps("%s %s" % (what, session)) + "\n")


def prompt(m):
    session = m["params"]["sessionId"]
    note("session/prompt", m)
    text = "".join(p.get("text", "") for p in m["params"]["prompt"])
    with open("prompts.jsonl", "a") as log:
        log.write(json.dumps(text) + "\n")
    event("prompt", session)
    open("transcript-" + session, "a").close()
    if os.path.exists("limit-once"):
        # The account is out of usage before the turn did anything: Claude's rejected rate-limit update, then the error, once.
        os.remove("limit-once")
        info = {"status": "rejected", "rateLimitType": "five_hour", "resetsAt": int(time.time()) + 3600}
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "usage_update", "used": 1, "size": 200000, "_meta": {"_claude/rateLimit": info}}}})
        send({"id": m["id"], "error": {"code": -32603, "message": "Internal error", "data": {"errorKind": "rate_limit"}}})
        return
    if "DIE" in text:
        os._exit(3)
    if "FAIL" in text:
        send({"id": m["id"], "error": {"code": -32603, "message": "boom in /Users/nobody/private"}})
        return
    if "STUBBORN" in text:
        # Ignores session/cancel: only the host's kill ends it.
        while True:
            time.sleep(1)
    if "HANG" in text or os.path.exists("hang-once") or os.path.exists("hang-silent-once"):
        if os.path.exists("hang-silent-once"):
            os.remove("hang-silent-once")
        elif os.path.exists("hang-once"):
            os.remove("hang-once")
            send({"method": "session/update", "params": {"sessionId": session, "update": {
                "sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "thinking"}}}})
        cancel.clear()
        cancel.wait()
        send({"id": m["id"], "result": {"stopReason": "cancelled"}})
        return
    if "SLOW" in text:
        time.sleep(2)
    chunk(session, "(pass)" if "QUIET" in text else "ok " + text)
    send({"id": m["id"], "result": {"stopReason": "end_turn"}})
    if "WAKE" in text:
        def later():
            time.sleep(0.5)
            chunk(session, "woke by itself")
        threading.Thread(target=later, daemon=True).start()


for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        continue
    method = m["method"]
    if method == "initialize" and os.path.exists("refuse-start"):
        with open("refuse-start") as why:
            send({"id": m["id"], "error": {"code": -32603, "message": why.read()}})
    elif method == "initialize":
        can = {"loadSession": True}
        if os.path.exists("can-close"):
            can["sessionCapabilities"] = {"close": {}}
        send({"id": m["id"], "result": {"protocolVersion": 1, "agentCapabilities": can}})
    elif method == "session/new":
        note("session/new", m)
        # Held while the file is there, so a test can look at the host before it has the new session.
        if os.path.exists("hold-new"):
            open("new-held", "w").close()
            while os.path.exists("hold-new"):
                time.sleep(0.05)
        if os.path.exists("fail-new"):
            os.remove("fail-new")
            send({"id": m["id"], "error": {"code": -32603, "message": "no session today"}})
            continue
        made = sid
        if os.path.exists("strict-load"):
            with open("news.jsonl", "a") as log:
                log.write("{}\n")
            with open("news.jsonl") as log:
                n = len(log.readlines()) - 1
            made = sid if n == 0 else "%s-%d" % (sid, n)
        event("new", made)
        send({"id": m["id"], "result": {"sessionId": made, "modes": modes("wider-new")}})
    elif method == "session/load":
        note("session/load", m)
        event("load", m["params"]["sessionId"])
        with open("loads.jsonl", "a") as log:
            log.write(json.dumps(m["params"]["sessionId"]) + "\n")
        if m["params"]["sessionId"].startswith("codex-") != (engine == "codex"):
            send({"id": m["id"], "error": {"code": -32002, "message": "Resource not found"}})
        elif os.path.exists("strict-load") and not os.path.exists("transcript-" + m["params"]["sessionId"]):
            send({"id": m["id"], "error": {"code": -32002, "message": "Resource not found"}})
        else:
            send({"id": m["id"], "result": {"modes": modes("wider-load")}})
    elif method == "session/close":
        event("close", m["params"]["sessionId"])
        with open("closes.jsonl", "a") as log:
            log.write(json.dumps(m["params"]["sessionId"]) + "\n")
        if os.path.exists("fail-close"):
            send({"id": m["id"], "error": {"code": -32603, "message": "can't close"}})
        else:
            send({"id": m["id"], "result": {}})
    elif method == "session/set_mode" and os.path.exists("hang-mode"):
        pass
    elif method == "session/set_mode" and engine == "codex":
        # The files that make a session wider also make it refuse, as for Claude below.
        if m["params"]["modeId"] in CODEX_MODES and not any(map(os.path.exists, ("wider-new", "wider-load"))):
            send({"id": m["id"], "result": {}})
        else:
            send({"id": m["id"], "error": {"code": -32602, "message": "Invalid params"}})
    elif method == "session/set_mode" and os.path.exists("five-modes"):
        with open("set-modes.jsonl", "a") as log:
            log.write(json.dumps(m["params"]["modeId"]) + "\n")
        send({"id": m["id"], "result": {}})
    elif method == "session/set_mode":
        send({"id": m["id"], "error": {"code": -32602, "message": "Invalid params"}})
    elif method == "session/prompt":
        threading.Thread(target=prompt, args=(m,), daemon=True).start()
    elif method == "session/cancel":
        cancel.set()
    elif "id" in m:
        send({"id": m["id"], "result": {}})

# A process that does not end when its input does.
if os.path.exists("linger"):
    time.sleep(60)
