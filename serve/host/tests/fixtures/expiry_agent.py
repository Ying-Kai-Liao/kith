"""ACP agent for the card expiry tests: asks for permission, then replies with what it heard."""

import json
import os
import sys
import threading
import time

lock = threading.Lock()
replies = {}
asked = 0


def send(value):
    with lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def say(text):
    send({"method": "session/update", "params": {"sessionId": "session", "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})


def ask(options):
    global asked
    asked += 1
    rpc_id = f"ask-{asked}"
    replies[rpc_id] = [threading.Event(), None]
    send({"id": rpc_id, "method": "session/request_permission", "params": {
        "sessionId": "session",
        "toolCall": {"toolCallId": rpc_id, "title": "Touch a file", "kind": "execute",
                     "rawInput": {"command": "touch kith-expiry"}},
        "options": options}})
    return rpc_id


def turn(request):
    # The host puts its own blocks (profile, context) around the message.
    text = " ".join(block.get("text", "") for block in request["params"]["prompt"])
    if "PLAIN" in text:
        say("plain reply")
    else:
        options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]
        if "BARE" not in text:
            options.append({"optionId": "no", "name": "Reject", "kind": "reject_once"})
        ids = [ask(options) for _ in range(2 if "TWIN" in text else 1)]
        # Read after the requests, so a test that sees it knows the host has handled them.
        say("asked.")
        if "AGAIN" in text:
            while not os.path.exists("again"):
                time.sleep(0.01)
            ids.append(ask(options))
            say(" asked again.")
        heard = []
        for rpc_id in ids:
            replies[rpc_id][0].wait()
            outcome = replies[rpc_id][1]["outcome"]
            heard.append(outcome.get("optionId") or outcome["outcome"])
        say(" heard " + ",".join(heard))
    send({"id": request["id"], "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if method is None:
        waiting = replies[message["id"]]
        waiting[1] = message["result"]
        waiting[0].set()
    elif method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": message["id"], "result": {"sessionId": "session", "modes": {"currentModeId": "default"}}})
    elif method == "session/prompt":
        threading.Thread(target=turn, args=(message,), daemon=True).start()
    elif "id" in message:
        send({"id": message["id"], "result": {}})
