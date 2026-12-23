"""Deterministic ACP agent for the Writer-mode actor tests (agent/bot/writer_tests.rs); no provider or network access.

One session per folder, named after it (`sess-<folder>`), so a test can seed the core's claim for the conversation before the agent
exists. A prompt says what to do: HANG waits for session/cancel, DIE exits at once (a process killed under its turn), FAIL answers with an
error that names a path, WAKE answers
and then writes by itself half a second later (the agent waking itself), STUBBORN ignores cancel, SLOW answers after two seconds, QUIET answers `(pass)` (a
room member with nothing to add: the room's round ends there, where an echo would start the next round until the budget is spent),
anything else is echoed.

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


def chunk(session, text):
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})


def prompt(m):
    session = m["params"]["sessionId"]
    note("session/prompt", m)
    text = "".join(p.get("text", "") for p in m["params"]["prompt"])
    with open("prompts.jsonl", "a") as log:
        log.write(json.dumps(text) + "\n")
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
        send({"id": m["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method == "session/new":
        note("session/new", m)
        made = sid
        if os.path.exists("strict-load"):
            with open("news.jsonl", "a") as log:
                log.write("{}\n")
            with open("news.jsonl") as log:
                n = len(log.readlines()) - 1
            made = sid if n == 0 else "%s-%d" % (sid, n)
        send({"id": m["id"], "result": {"sessionId": made}})
    elif method == "session/load":
        note("session/load", m)
        with open("loads.jsonl", "a") as log:
            log.write(json.dumps(m["params"]["sessionId"]) + "\n")
        if m["params"]["sessionId"].startswith("codex-") != (engine == "codex"):
            send({"id": m["id"], "error": {"code": -32002, "message": "Resource not found"}})
        elif os.path.exists("strict-load") and not os.path.exists("transcript-" + m["params"]["sessionId"]):
            send({"id": m["id"], "error": {"code": -32002, "message": "Resource not found"}})
        else:
            send({"id": m["id"], "result": {}})
    elif method == "session/prompt":
        threading.Thread(target=prompt, args=(m,), daemon=True).start()
    elif method == "session/cancel":
        cancel.set()
    elif "id" in m:
        send({"id": m["id"], "result": {}})
