"""Deterministic ACP agent for delegation tests; no provider or network access."""

import json
import pathlib
import sys
import threading
import time

output_lock = threading.Lock()
cancel = threading.Event()
permission = threading.Event()
permission_reply = None


def send(value):
    with output_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(value):
    send({"method": "session/update", "params": {"sessionId": "session", "update": value}})


def prompt(request):
    text = request["params"]["prompt"][0]["text"]
    with open("prompts.jsonl", "a") as log:
        log.write(json.dumps(text) + "\n")
    # What a resume after a host restart does, set by a marker file in the agent's folder.
    resumed = "Kith restarted on this computer" in text
    if resumed:
        while pathlib.Path("resume-block").exists() and not cancel.wait(0.01):
            pass
        if pathlib.Path("resume-silent").exists():
            send({"id": request["id"], "result": {"stopReason": "end_turn"}})
            return
        if pathlib.Path("resume-fail").exists():
            send({"id": request["id"], "error": {"code": -32000, "message": "fixture failure"}})
            return
    if "PERMISSION" in text:
        send({"id": "permission", "method": "session/request_permission", "params": {
            "sessionId": "session", "toolCall": {"toolCallId": "edit", "title": "Edit a file"},
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
        }})
        while not cancel.is_set() and not permission.wait(0.01):
            pass
    while "BLOCK" in text and not pathlib.Path("release").exists() and not cancel.wait(0.01):
        pass
    if text.startswith("[Group chat") or "\n[Group chat" in text:
        while "BLOCK" in text and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        if cancel.is_set():
            send({"id": request["id"], "result": {"stopReason": "cancelled"}})
            return
        # A room turn: answer only when the user spoke last, otherwise pass.
        room = text.split("New messages in the room (oldest first):\n", 1)[-1].split("\n\n", 1)[0]
        last = room.strip().splitlines()[-1] if "New messages" in text else ""
        reply = "reply: group" if last.startswith("User:") else "(pass)"
        if "MENTIONB" in last:
            reply = "@b over to you"
        # A turn that only sends a file writes nothing.
        if "SILENT" in text:
            reply = ""
        # A chatty room never runs dry: every reply carries the marker the next speaker answers.
        if "CHATTY" in room:
            reply = "CHATTY ok"
        # Two chunks, apart: the streamed entry is rewritten before it's final.
        if reply:
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply[:3]}})
            time.sleep(0.4)
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply[3:]}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if cancel.is_set():
        send({"id": request["id"], "result": {"stopReason": "cancelled"}})
    elif "FAIL" in text:
        send({"id": request["id"], "error": {"code": -32000, "message": "fixture failure"}})
    elif "REFUSE" in text:
        send({"id": request["id"], "result": {"stopReason": "refusal"}})
    else:
        if "EMPTY" not in text:
            update({"sessionUpdate": "agent_message_chunk", "content": {
                "type": "text", "text": "reply: " + text.split("\n\n")[-1],
            }})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        send({"id": request["id"], "result": {"agentCapabilities": {
            "loadSession": True, "_meta": {"claudeCode": {}},
        }}})
    elif method == "session/load" and pathlib.Path("no-load").exists():
        send({"id": request["id"], "error": {"code": -32000, "message": "no such session"}})
    elif method in ("session/new", "session/load"):
        with open("sessions.jsonl", "a") as log:
            log.write(json.dumps(request) + "\n")
        pathlib.Path("servers.json").write_text(json.dumps(request["params"]["mcpServers"]))
        send({"id": request["id"], "result": {"sessionId": "session", "modes": {"currentModeId": "default"}}})
    elif method == "session/prompt":
        cancel = threading.Event()
        permission = threading.Event()
        threading.Thread(target=prompt, args=(request,), daemon=True).start()
    elif method == "session/cancel":
        cancel.set()
    elif request.get("id") == "permission":
        permission_reply = request.get("result")
        permission.set()
    elif "id" in request:
        send({"id": request["id"], "result": {}})
