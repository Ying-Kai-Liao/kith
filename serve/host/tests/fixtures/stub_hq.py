#!/usr/bin/env python3
"""A stand-in for the `kith` CLI: `ls --json` lists one agent, `<agent> --launch-json` describes how to start it,
`project ls --json` lists the projects in `projects.json` (`{"projects": [...]}`) and `project add <id> <path>` adds one.
What it prints for those three is the kernel contract's (serve/contract/kernel/contract.json), as the real kith's is.

STUB_HQ_HOME is the agent's folder. Every call is appended to calls.jsonl there (arguments, KITH_VIA, working
directory). `house set permission MODE` writes the file `permission` there, which --info-json and --launch-json report
(an empty MODE removes it), as kith keeps its per-agent choice. `cost limit house --json` prints `limit.json` there (no
limit without it); `house set limit N` writes `limit_set` and removes `limit.json`. A file named `fail` in that folder
makes --launch-json fail with its text on stderr. For an invited person's launch (KITH_PERSON set), `grants.json` there
(`{"read": [...]}`) stands in for what the real kernel's `kith-permit apply` puts in the settings: the folders their
conversation was given, as `sandbox.filesystem.allowRead`.
"""
import json
import os
import sys

home = os.environ["STUB_HQ_HOME"]
args = sys.argv[1:]
with open(os.path.join(home, "calls.jsonl"), "a", encoding="utf-8") as log:
    log.write(json.dumps({"args": args, "via": os.environ.get("KITH_VIA") or os.environ.get("HQ_VIA"), "cwd": os.getcwd(),
                          "person": os.environ.get("KITH_PERSON") or None,
                          "room_members": os.environ.get("KITH_ROOM_MEMBERS"),
                          "room_owner_only": os.environ.get("KITH_ROOM_OWNER_ONLY"),
                          "room_projects": os.environ.get("KITH_ROOM_PROJECTS")}) + "\n")

def call_model():
    """`set call-model` keeps the choice in `call_model`; like kith, default (or none) is sonnet and `own` is the agent's own."""
    path = os.path.join(home, "call_model")
    chosen = open(path, encoding="utf-8").read().strip() if os.path.exists(path) else ""
    return chosen or "sonnet", ("" if chosen == "own" else chosen or "sonnet")


def main_account():
    """The agent's main account (`kith account use`), kept in the file `main` there; without it, the default login."""
    path = os.path.join(home, "main")
    return (open(path, encoding="utf-8").read().strip() if os.path.exists(path) else "") or "claude"


def main_json():
    path = os.path.join(home, "main")
    chosen = open(path, encoding="utf-8").read().strip() if os.path.exists(path) else ""
    return {"id": main_account(), "source": "agent" if chosen else "default", "harness": "claude", "ready": True}


def schedules():
    """The agent's jobs, as kith-info lists them: `schedules.json` there, none without it."""
    path = os.path.join(home, "schedules.json")
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else []


def setting(name):
    """`set model|effort|harness` keeps the choice in the file of that name; none means the agent's default."""
    path = os.path.join(home, name)
    return (open(path, encoding="utf-8").read().strip() if os.path.exists(path) else "") or None


def permission(default):
    path = os.path.join(home, "permission")
    return open(path, encoding="utf-8").read().strip() if os.path.exists(path) else default


# --- a small kernel for the managed account set -----------------------------------------------------------------------
# With a file `kernel.json` in the agent's folder the stub answers `--accounts-json`, `account list|set|pin|unpin|policy|
# cross-harness|out|clear|add|remove|pick` and `backup list` the way kernel/lib/kith_accounts.py does (docs/accounts.md),
# for the one agent `house` (a Claude agent): {"set": [ids], "agents": {"house": {"accounts"?: [ids], "pin"?: {id, only}}},
# "policy", "cross", "out": {id: {out_until, reason}}, "signed_out": {id: why}, "usage": {id: reading}}. Without the file
# the older stub answers (`--backups-json`, `chain_settings.json`), as a kith from before the account set does.
import time as _time


def kernel_path():
    return os.path.join(home, "kernel.json")


def kernel_on():
    return os.path.exists(kernel_path())


def kernel():
    st = {"set": [], "agents": {}, "policy": "fill", "cross": False, "out": {}, "signed_out": {}, "usage": {}}
    st.update(json.load(open(kernel_path(), encoding="utf-8")))
    return st


def kernel_save(st):
    # Replaced whole: the host reads while a background `account out` writes, and a half-written file is not JSON.
    tmp = kernel_path() + ".%d.tmp" % os.getpid()
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(st, f)
    os.replace(tmp, kernel_path())


def family(i):
    return "claude" if i.split(":")[0] in ("claude", "claude-api") else i.split(":")[0]


def layout(st):
    a = st["agents"].get("house", {})
    ids = a.get("accounts", st["set"])
    own = [i for i in ids if family(i) == "claude"]
    foreign = [i for i in ids if family(i) != "claude"] if "accounts" in a or st["cross"] else []
    pin = a.get("pin")
    if not own and not ("accounts" in a and not ids and pin):
        own = ["claude"]
    if pin:
        own, foreign = [i for i in own if i != pin["id"]], [i for i in foreign if i != pin["id"]]
    return pin, own, foreign


def static_order(st):
    pin, own, foreign = layout(st)
    if pin:
        return ([pin["id"]] if pin["only"] else [pin["id"]] + own + foreign), pin
    return own + foreign, None


def status_of(st, i, now):
    o = st["out"].get(i)
    if o and o["out_until"] > now:
        return {"status": "out", "why": "out of usage", "out_until": o["out_until"], "reason": o["reason"]}
    if i in st["signed_out"]:
        return {"status": "signed_out", "why": st["signed_out"][i], "fix": "kith account login " + i}
    return {"status": "ready", "why": None}


def row_of(st, i, now, order):
    h, _, n = i.partition(":")
    stt = status_of(st, i, now)
    pins = [{"agent": k, "only": bool(v["pin"]["only"])} for k, v in st["agents"].items() if v.get("pin", {}).get("id") == i]
    row = {"id": i, "harness": family(i), "account": n or None, "kind": "api-key" if h == "claude-api" else "subscription",
           "in_set": i in order, "order": order.index(i) + 1 if i in order else None, "status": stt["status"],
           "ready": stt["status"] == "ready", "why": stt.get("why"), "fix": stt.get("fix"),
           "usage": st["usage"].get(i), "last_started": None, "pins": pins, "logged_in": stt["status"] != "signed_out"}
    if n:
        row.update(name=n, dir="/secret/dir/" + i)
    if stt["status"] == "out":
        row["out_until"], row["reason"] = stt["out_until"], stt["reason"]
    return row


def kernel_pick(st, now):
    order, pin = static_order(st)
    cands = [i for i in order if status_of(st, i, now)["status"] == "ready"]
    skipped = [{"id": i, **{k: v for k, v in status_of(st, i, now).items() if k != "fix" and v is not None}}
               for i in order if status_of(st, i, now)["status"] != "ready"]
    return {"version": 1, "agent": "house", "harness": "claude", "policy": st["policy"], "pin": pin,
            "cross_harness": st["cross"], "candidates": cands or order[:1], "skipped": skipped, "all_out": not cands}


def kernel_accounts_json(st, now):
    order, pin = static_order(st)
    p = kernel_pick(st, now)
    return {"version": 1, "agent": "house", "harness": "claude", "policy": st["policy"], "pin": pin, "main": order[0],
            "cross_harness": st["cross"], "own": st["agents"].get("house", {}).get("accounts"), "order": order, "candidates": p["candidates"], "all_out": p["all_out"],
            "skipped": p["skipped"], "accounts": [row_of(st, i, now, order) for i in order]}


def kernel_command():
    st, now = kernel(), _time.time()
    sub, rest = args[1], args[2:]
    agent = rest[rest.index("--agent") + 1] if "--agent" in rest else None
    ids = [a for a in rest if not a.startswith("--") and a != agent]
    if sub == "list":
        every = list(dict.fromkeys(st["set"] + [i for a in st["agents"].values() for i in a.get("accounts", [])]
                                   + [a["pin"]["id"] for a in st["agents"].values() if a.get("pin")] + ["claude"]
                                   + list(st["out"]) + list(st["signed_out"])))
        print(json.dumps([row_of(st, i, now, st["set"]) for i in every]))
        return
    if sub == "policy":
        if ids:
            st["policy"] = ids[0]
        print(st["policy"])
    elif sub == "cross-harness":
        if ids:
            st["cross"] = ids[0] == "on"
        print("on" if st["cross"] else "off")
    elif sub == "set":
        if "--reset" in rest:
            st["agents"].get(agent, {}).pop("accounts", None)
        elif agent:
            st["agents"].setdefault(agent, {})["accounts"] = ids
        else:
            st["set"] = ids
    elif sub == "pin":
        st["agents"].setdefault(ids[0], {})["pin"] = {"id": ids[1], "only": "--only" in rest}
    elif sub == "unpin":
        st["agents"].setdefault(ids[0], {}).pop("pin", None)
    elif sub == "out":
        until = int(rest[rest.index("--until") + 1]) if "--until" in rest else int(now) + 3600
        reason = rest[rest.index("--reason") + 1] if "--reason" in rest else "manual"
        if not ("--extend" in rest and st["out"].get(ids[0], {}).get("out_until", 0) > until):
            st["out"][ids[0]] = {"out_until": until, "reason": reason}
    elif sub == "clear":
        st["out"].pop(ids[0], None)
    elif sub == "remove":
        st["set"] = [i for i in st["set"] if i != ids[0]]
    elif sub == "add":
        i = ids[0] + ":" + ids[1]
        if "--yes" not in rest and ids[0] == "claude":
            print("WARNING: use several Claude accounts at your own risk.")
            sys.exit(1)
        st["set"] = list(dict.fromkeys(st["set"] + [i]))
        # The state is saved before the marker a test waits on: a test that sees the marker reads the new set.
        kernel_save(st)
        open(os.path.join(home, "login_ran"), "w", encoding="utf-8").write("login " + i)
    elif sub == "pick":
        print(json.dumps(kernel_pick(st, now)))
    kernel_save(st)


def made_agents():
    """Agents `new` made: folders under `made/`, with the settings `set` wrote beside them."""
    root = os.path.join(home, "made")
    return sorted(os.listdir(root)) if os.path.isdir(root) else []


if args == ["ls", "--json"]:
    listed = [{"name": "house", "description": "Keeps the house", "home": home, "model": None,
               "effort": None, "harness": "claude"}]
    for name in made_agents():
        folder = os.path.join(home, "made", name)
        read = lambda key: open(os.path.join(folder, key), encoding="utf-8").read().strip() if os.path.exists(os.path.join(folder, key)) else None
        listed.append({"name": name, "description": read("description"), "home": folder, "model": read("model"),
                       "effort": read("effort"), "harness": read("harness") or "claude"})
    print(json.dumps(listed))
elif args[:1] == ["new"] and args[-1] == "--json" and len(args) == 4:
    # kith's `new --json`: {agent, home, dir, description}; a refusal is {ok: false, error} on stdout, exit 1.
    folder = os.path.join(home, "made", args[1])
    if os.path.exists(folder) or args[1] == "house":
        print(json.dumps({"ok": False, "error": f'kith: there is already an agent called "{args[1]}"'}))
        sys.exit(1)
    os.makedirs(os.path.join(folder, "role"))
    open(os.path.join(folder, "description"), "w", encoding="utf-8").write(args[2])
    print(json.dumps({"ok": True, "agent": args[1], "home": folder, "dir": os.path.join(folder, "role"), "description": args[2]}))
elif len(args) == 5 and args[0] in made_agents() and args[1] == "set" and args[4] == "--json":
    # `<made agent> set model|effort|harness VALUE --json`: kept in a file of that name beside the agent.
    open(os.path.join(home, "made", args[0], args[2]), "w", encoding="utf-8").write(args[3])
    print(json.dumps({"agent": args[0], "setting": args[2], "value": args[3], "previous": None, "changed": True}))
elif args[:2] == ["project", "ls"]:
    path = os.path.join(home, "projects.json")
    print(open(path, encoding="utf-8").read() if os.path.exists(path) else '{"projects": []}')
elif args[:2] == ["project", "add"]:
    path = os.path.join(home, "projects.json")
    projects = json.load(open(path, encoding="utf-8"))["projects"] if os.path.exists(path) else []
    if any(p["id"] == args[2] for p in projects):
        print(f"project {args[2]} already exists", file=sys.stderr)
        sys.exit(1)
    projects.append({"id": args[2], "paths": [args[3]], "home": args[3], "remotes": [], "parent": None,
                     "memory": os.path.join(home, "state", "projects", args[2]), "exists": True})
    json.dump({"projects": projects}, open(path, "w", encoding="utf-8"))
elif args[:3] == ["house", "set", "permission"] and len(args) == 4:
    path = os.path.join(home, "permission")
    if args[3] == "nonsense":
        print("kith: permission_mode 'nonsense' is not one of default, manual", file=sys.stderr)
        sys.exit(1)
    if args[3]:
        open(path, "w", encoding="utf-8").write(args[3])
    elif os.path.exists(path):
        os.remove(path)
elif args[:2] == ["house", "set"] and args[2] in ("model", "effort", "harness") and args[-1] == "--json":
    # kith's --json shape: {agent, setting, value, previous, changed}; a refusal is {ok: false, error} on stdout, exit 2.
    name, value = args[2], args[3]
    if name == "effort" and value not in ("default", "low", "medium", "high", "xhigh", "max"):
        print(json.dumps({"ok": False, "error": f"effort {value} is not one of low, medium, high, xhigh, max"}))
        sys.exit(2)
    model = args[args.index("--model") + 1] if "--model" in args else setting("model")
    harness = value if name == "harness" else (setting("harness") or "claude")
    if model in ("opus", "sonnet", "haiku") and harness != "claude":
        print(json.dumps({"ok": False, "error": f"a Claude model needs a Claude harness (harness is {harness})"}))
        sys.exit(2)
    previous = setting(name)
    new = None if value == "default" else value
    writes = [(name, new)]
    if name == "harness":
        writes.append(("model", None if model == "default" else model))
    for key, val in writes:
        path = os.path.join(home, key)
        if val:
            open(path, "w", encoding="utf-8").write(val)
        elif os.path.exists(path):
            os.remove(path)
    print(json.dumps({"agent": "house", "setting": name, "value": new, "previous": previous, "changed": previous != new}))
elif args[:3] == ["house", "set", "call-model"] and len(args) == 4:
    path = os.path.join(home, "call_model")
    if args[3] == "default":
        if os.path.exists(path):
            os.remove(path)
    else:
        open(path, "w", encoding="utf-8").write(args[3])
elif args[:2] == ["schedule", "add"] and len(args) > 3:
    # `schedule add AGENT ... --json`: a job into `schedules.json` (an edit of an id keeps its person), kith-sched's
    # `{"ok", "replaced", "job"}` printed. The calls.jsonl line has the argv and the person it ran as.
    jobs = schedules()
    rest = [a for a in args[3:] if a != "--json"]
    flags = {}
    while len(rest) >= 2 and rest[-2].startswith("-") and rest[-2] in ("--id", "--name", "--timeout", "--tz", "--trigger", "-m", "-e", "-H"):
        flags[rest[-2]] = rest[-1]
        rest = rest[:-2]
    job_id = flags.get("--id") or f"job-{len(jobs) + 1}"
    old = next((j for j in jobs if j["id"] == job_id), None)
    job = {"id": job_id, "person": old.get("person") if old else None, "paused": False, "task": rest[-1], "args": rest}
    jobs = [j for j in jobs if j["id"] != job_id] + [job]
    json.dump(jobs, open(os.path.join(home, "schedules.json"), "w", encoding="utf-8"))
    print(json.dumps({"ok": True, "replaced": old is not None, "job": {"id": job_id}}))
elif args[:2] == ["schedule", "log"] and len(args) == 4:
    # `schedule log AGENT[/ID] --json`: `runs.json` there, `{"runs": [...]}`.
    path = os.path.join(home, "runs.json")
    print(json.dumps({"runs": json.load(open(path, encoding="utf-8")) if os.path.exists(path) else []}))
elif args[:1] == ["schedule"] and len(args) == 4 and args[1] in ("pause", "resume", "rm", "run"):
    # kith-sched's own edits of `schedules.json`; `run` marks the job running.
    jobs = schedules()
    job = next((j for j in jobs if j["id"] == args[3]), None)
    if job is None:
        print(f"kith-sched: {args[2]} has no job {args[3]}", file=sys.stderr)
        sys.exit(1)
    if args[1] == "rm":
        jobs.remove(job)
    elif args[1] == "run":
        job["running"] = True
    else:
        job["paused"] = args[1] == "pause"
    json.dump(jobs, open(os.path.join(home, "schedules.json"), "w", encoding="utf-8"))
elif kernel_on() and args[:1] == ["account"] and len(args) > 1:
    kernel_command()
elif kernel_on() and args == ["house", "--accounts-json"]:
    print(json.dumps(kernel_accounts_json(kernel(), _time.time())))
elif kernel_on() and args[:2] == ["backup", "list"]:
    st = kernel()
    order, _ = static_order(st)
    print(json.dumps({"agent": "house", "source": "agent" if "accounts" in st["agents"].get("house", {}) else "global",
                      "backups": [{"id": i, "ready": status_of(st, i, _time.time())["status"] == "ready"} for i in order[1:]],
                      "main": {"id": order[0], "source": "global", "harness": "claude", "ready": True}}))
elif args[:2] == ["account", "use"]:
    # `account use ID --agent house` / `account use --reset --agent house`: the main account, in `main`.
    path = os.path.join(home, "main")
    if "--reset" in args:
        if os.path.exists(path):
            os.remove(path)
    elif args[2].split(":")[0] not in ("claude", "claude-api"):
        print(f"{args[2]} can't be the main account of a claude agent", file=sys.stderr)
        sys.exit(2)
    else:
        open(path, "w", encoding="utf-8").write(args[2])
elif args[:2] in (["backup", "list"], ["account", "list"]) or args[:3] in (["account", "backup", "set"], ["account", "backup", "reset"]):
    # The chain settings (`chain_settings.json`: {"backups": [...], "agents": {name: [...]}}) and the extra accounts
    # (`accounts.json`: [{"id", "logged_in", "why"?}]). An id listed in `not_ready.json` ({id: why}) is not ready.
    path = os.path.join(home, "chain_settings.json")
    st = json.load(open(path, encoding="utf-8")) if os.path.exists(path) else {"backups": [], "agents": {}}
    opt = args[args.index("--agent") + 1] if "--agent" in args else None
    if args[:2] == ["account", "list"]:
        acc = os.path.join(home, "accounts.json")
        print(open(acc, encoding="utf-8").read() if os.path.exists(acc) else "[]")
    elif args[0] == "backup":
        bad = os.path.join(home, "not_ready.json")
        bad = json.load(open(bad, encoding="utf-8")) if os.path.exists(bad) else {}
        ids = st["agents"].get(opt, st["backups"]) if opt else st["backups"]
        rows = []
        for i in ids:
            row = {"id": i, "ready": i not in bad}
            if i in bad:
                row["why"] = bad[i]
                row["fix"] = "kith account add " + i.replace(":", " ")
            rows.append(row)
        main = main_json() if opt else {"id": None, "source": "global", "harness": None}
        print(json.dumps({"agent": opt, "source": "agent" if opt and opt in st["agents"] else "global", "backups": rows,
                          "main": main}))
    else:
        if args[2] == "reset":
            st["agents"].pop(opt, None)
        else:
            ids = [a for a in args[3:] if a != "--agent" and a != opt]
            if opt:
                st["agents"][opt] = ids
            else:
                st["backups"] = ids
        json.dump(st, open(path, "w", encoding="utf-8"))
elif args == ["house", "--info-json"]:
    fail = os.path.join(home, "info_fail")
    if os.path.exists(fail):
        print(open(fail, encoding="utf-8").read(), file=sys.stderr)
        sys.exit(1)
    memory = os.path.join(home, "memory")
    names = sorted(n for n in os.listdir(memory) if os.path.isfile(os.path.join(memory, n))) if os.path.isdir(memory) else []
    files = [{"path": n, "bytes": os.path.getsize(os.path.join(memory, n)), "modified": "2026-10-22T00:00:00Z"} for n in names]
    print(json.dumps({
        "version": 1, "agent": "house", "description": "Keeps the house", "harness": setting("harness") or "claude",
        "model": setting("model"), "effort": setting("effort"), "permission_mode": permission("auto"), "home": home,
        "call_model": call_model()[0], "call_model_effective": call_model()[1],
        "role": {"path": home + "/role", "intro": "Keeps the house.", "sections": [{"title": "Not yours", "text": "Money."}]},
        "package": {"version": None, "remote": None, "dirty": False, "unpushed": 0, "pinned": None},
        "skills": [], "tools": [], "mcp_servers": [], "plugins": [], "projects": [], "schedules": schedules(), "cost": None,
        "memory": {"dir": memory, "files": files, "total_bytes": sum(f["bytes"] for f in files)}, "errors": {},
        "future_key": True,
    }))
elif args[:2] == ["memory", "search"]:
    if os.path.exists(os.path.join(home, "search_fail")):
        print("search broke", file=sys.stderr)
        sys.exit(1)
    n = int(args[args.index("-n") + 1])
    hit = {"path": "notes.md", "line": 1, "agent": args[args.index("--agent") + 1], "snippet": f"{args[2]} agent={args[args.index('--agent') + 1]}"}
    print(json.dumps({"hits": ([hit] * 3)[:n]}))
elif args == ["cost", "record"]:
    # A tidy-up's cost row: the JSON on stdin and who it is for.
    with open(os.path.join(home, "cost.jsonl"), "a", encoding="utf-8") as cost:
        cost.write(json.dumps({"row": json.load(sys.stdin), "agent": os.environ.get("KITH_AGENT"),
                               "via": os.environ.get("KITH_VIA")}) + "\n")
elif args == ["cost", "limit", "house", "--json"]:
    # `limit.json` there is where house stands against its monthly limit; without it, no limit.
    path = os.path.join(home, "limit.json")
    print(open(path, encoding="utf-8").read() if os.path.exists(path)
          else json.dumps({"agent": "house", "limit": None, "at": "ask", "over": False}))
elif args[:3] == ["house", "set", "limit"] and len(args) == 4:
    # Raising it puts house under the limit again.
    open(os.path.join(home, "limit_set"), "w", encoding="utf-8").write(args[3])
    if os.path.exists(os.path.join(home, "limit.json")):
        os.remove(os.path.join(home, "limit.json"))
elif args == ["house", "--backups-json"]:
    # `chain.json` is the chain after the agent's own login; without one the agent has no backups.
    path = os.path.join(home, "chain.json")
    chain = json.load(open(path, encoding="utf-8")) if os.path.exists(path) else []
    own = "codex" if setting("harness") == "codex" else "claude"
    main = main_account() if own == "claude" else "codex"
    primary = {"id": main, "harness": own, "account": main.split(":")[1] if ":" in main else None,
               "kind": "primary", "ready": True}
    chain = [e for e in chain if e["id"] != main]
    print(json.dumps({"version": 1, "agent": "house", "chain": [primary] + chain}))
elif args[:2] == ["house", "--launch-json"]:
    fail = os.path.join(home, "fail")
    if os.path.exists(fail):
        print(open(fail, encoding="utf-8").read(), file=sys.stderr)
        sys.exit(1)
    backup = args[args.index("--backup") + 1] if "--backup" in args else None
    backup = backup or (args[args.index("--account") + 1] if "--account" in args else None)
    # A file named `launch_fail_<entry>` (":" as "_") makes hq refuse that entry, as it does one it can't run.
    if backup and os.path.exists(os.path.join(home, "launch_fail_" + backup.replace(":", "_"))):
        print(f"{backup} is not logged in", file=sys.stderr)
        sys.exit(4)
    # A backup entry is `<harness>[:<name>][@<model>]`.
    entry, _, entry_model = (backup or "").partition("@")
    harness = "codex" if entry.split(":")[0] == "codex" else "claude"
    if not backup and setting("harness") == "codex":
        harness = "codex"
    # An agent on another ACP engine (the file `harness`): the launch also names the engine, as the real kernel does.
    own = setting("harness")
    other = own if not backup and own not in (None, "claude", "codex") else None
    if other:
        harness = other
    account_id = entry or ("codex" if harness == "codex" else static_order(kernel())[0][0] if kernel_on() else main_account())
    account = account_id.split(":")[1] if ":" in account_id else None
    # On Codex the model is the entry's own, else the agent's when Codex is its harness; the effort is the agent's.
    codex_model = entry_model or (setting("model") if setting("harness") == "codex" else None)
    model = args[args.index("-m") + 1] if "-m" in args else codex_model if harness == "codex" else "haiku"
    effort = setting("effort") if harness == "codex" else None
    project = args[args.index("-p") + 1] if "-p" in args else None
    settings = {"hooks": {"SessionStart": []}}
    grants = os.path.join(home, "grants.json")
    if os.environ.get("KITH_PERSON") and os.path.exists(grants):
        settings["sandbox"] = {"filesystem": {"allowRead": json.load(open(grants, encoding="utf-8"))["read"]}}
    # A room person's run is boxed: the real kernel always lists what it may not read, and `send_file` needs the list.
    if (os.environ.get("KITH_PERSON") or "").startswith("room-"):
        settings["sandbox"] = {"filesystem": {"denyRead": ["/"]}}
    print(json.dumps({
        "version": 1, "agent": "house", "agent_version": "v1", "harness": harness, "cwd": home,
        "backup": backup, "provider": harness, "account": account, "account_id": account_id,
        "env": {"KITH_AGENT": "house", "HQ_AGENT": "house", "KITH_VIA": os.environ.get("KITH_VIA", ""), "HQ_VIA": os.environ.get("KITH_VIA", ""), "KITH_MODEL": model or "", "HQ_MODEL": model or "",
                "KITH_PROVIDER": harness, "KITH_ACCOUNT": account or "", "KITH_ACCOUNT_ID": account_id, "KITH_BACKUP": backup or "",
                "KITH_OWNER": "0" if os.environ.get("KITH_PERSON") else "1"},
        "system_prompt": "You are house, the household keeper.",
        "settings": settings,
        "mcp_servers": {"pantry": {"command": "pantry-mcp", "args": [], "env": {}}},
        "add_dirs": [home + "/data"], "allowed_tools": ["Read"], "disable_slash_commands": True,
        "model": model, "effort": effort, "project": project, "call_model": call_model()[1] or None,
        "permission_mode": permission("default") or None,
        "cost_tag": {"agent": "house", "version": "v1", "model": model, "effort": None, "via": os.environ.get("KITH_VIA") or "cli",
                     "project": project, "person": os.environ.get("KITH_PERSON") or None},
        "claude_args": [],
        **({"engine": other, "acp": None, "registry": other, "role_prompt": "none"} if other else {}),
    }))
else:
    print("unknown agent", file=sys.stderr)
    sys.exit(2)
