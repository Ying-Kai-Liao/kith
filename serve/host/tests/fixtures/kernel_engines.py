#!/usr/bin/env python3
"""`kernel_agents.py` that launches an account chain's entries as the engines they name (the cross-engine thread tests of
agent/bot/writer_cross_engine_tests.rs). Everything but `<agent> --launch-json` is `kernel_agents.py`'s own answer.

A launch with `--backup <entry>` is the entry's: `codex` or `codex:<name>` runs as Codex, any other as Claude. A launch without
one is the agent's own: Codex when the file `own-engine` in the agent's folder says `codex`. The launch says it as the real
kernel's does (`harness`, `provider`, `KITH_PROVIDER`, `KITH_BACKUP`, `KITH_ACCOUNT_ID`), so the host starts the process as that
engine and `writer_agent.py` answers as it. Every launch is appended to `launches.jsonl` in the agent's folder: the entry it
named (null for the agent's own) and the engine it ran as.
"""
import json
import os
import subprocess
import sys

args = sys.argv[1:]
here = os.path.dirname(os.path.abspath(__file__))
done = subprocess.run([sys.executable, os.path.join(here, "kernel_agents.py")] + args, capture_output=True, text=True)
if not (len(args) >= 2 and args[1] == "--launch-json") or done.returncode != 0:
    sys.stdout.write(done.stdout)
    sys.stderr.write(done.stderr)
    sys.exit(done.returncode)

launch = json.loads(done.stdout)
backup = args[args.index("--backup") + 1] if "--backup" in args else None
own = None
try:
    with open(os.path.join(launch["cwd"], "own-engine"), encoding="utf-8") as f:
        own = f.read().strip()
except OSError:
    pass
entry = backup or ("codex" if own == "codex" else None)
engine = "codex" if entry and entry.split(":")[0] == "codex" else "claude"
account_id = entry or "claude"
launch.update({"harness": engine, "provider": engine, "backup": backup, "account_id": account_id,
               "account": account_id.split(":")[1] if ":" in account_id else None})
launch["env"].update({"KITH_PROVIDER": engine, "KITH_BACKUP": backup or "", "KITH_ACCOUNT_ID": account_id})
with open(os.path.join(launch["cwd"], "launches.jsonl"), "a", encoding="utf-8") as log:
    log.write(json.dumps({"backup": backup, "engine": engine}) + "\n")
print(json.dumps(launch))
