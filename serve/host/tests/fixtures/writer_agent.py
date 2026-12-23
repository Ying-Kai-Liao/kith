"""Deterministic ACP agent for the Writer-mode actor tests (agent/bot/writer_tests.rs); no provider or network access.

One session per folder, named after it (`sess-<folder>`), so a test can seed the core's claim for the conversation before the agent
exists. A prompt says what to do: HANG waits for session/cancel, DIE exits at once (a process killed under its turn), FAIL answers with an
error that names a path, WAKE answers
and then writes by itself half a second later (the agent waking itself), STUBBORN ignores cancel, SLOW answers after two seconds, QUIET answers `(pass)` (a
room member with nothing to add: the room's round ends there, where an echo would start the next round until the budget is spent),
anything else is echoed.

A folder with a file `wider-load` (or `wider-new`) reports a loaded (or new) session in the mode the file names (empty: bypass;
`none`: no mode), and refuses `session/set_mode`; with `hang-mode` it never answers it. With `can-close` the agent closes sessions.

A folder with a file `refuse-start` refuses `initialize` with the file's text as the error.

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
sid = "sess-" + folder


def send(value):
    with lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def modes(which):
    """The mode a session reports: `default`, what the stand-in kernel asks for, or what the file `which` says."""
    now = "default"
    if os.path.exists(which):
        with open(which) as named:
            now = named.read().strip() or "bypassPermissions"
    if now == "none":
        return None
    return {"currentModeId": now, "availableModes": [{"id": "default"}, {"id": "bypassPermissions"}]}


def chunk(session, text):
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})


def prompt(m):
    session = m["params"]["sessionId"]
    text = "".join(p.get("text", "") for p in m["params"]["prompt"])
    with open("prompts.jsonl", "a") as log:
        log.write(json.dumps(text) + "\n")
    open("transcript-" + session, "a").close()
    if "DIE" in text:
        os._exit(3)
    if "FAIL" in text:
        send({"id": m["id"], "error": {"code": -32603, "message": "boom in /Users/nobody/private"}})
        return
    if "STUBBORN" in text:
        # Ignores session/cancel: only the host's kill ends it.
        while True:
            time.sleep(1)
    if "HANG" in text:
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
        made = sid
        if os.path.exists("strict-load"):
            with open("news.jsonl", "a") as log:
                log.write("{}\n")
            with open("news.jsonl") as log:
                n = len(log.readlines()) - 1
            made = sid if n == 0 else "%s-%d" % (sid, n)
        send({"id": m["id"], "result": {"sessionId": made, "modes": modes("wider-new")}})
    elif method == "session/load":
        with open("loads.jsonl", "a") as log:
            log.write(json.dumps(m["params"]["sessionId"]) + "\n")
        if os.path.exists("strict-load") and not os.path.exists("transcript-" + m["params"]["sessionId"]):
            send({"id": m["id"], "error": {"code": -32002, "message": "Resource not found"}})
        else:
            send({"id": m["id"], "result": {"modes": modes("wider-load")}})
    elif method == "session/set_mode" and os.path.exists("hang-mode"):
        pass
    elif method == "session/set_mode":
        send({"id": m["id"], "error": {"code": -32602, "message": "Invalid params"}})
    elif method == "session/prompt":
        threading.Thread(target=prompt, args=(m,), daemon=True).start()
    elif method == "session/cancel":
        cancel.set()
    elif "id" in m:
        send({"id": m["id"], "result": {}})
