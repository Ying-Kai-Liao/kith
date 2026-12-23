#!/usr/bin/env python3
"""`stub_hq.py` whose listing names the agent's engine as the real kernel's does: `ls --json` says `harness: codex` for the agent
`house` when its folder's file `harness` says so (`stub_hq.py` always lists Claude there). The host takes the bot's backend from that
listing and names the turn's engine from it (the cross-engine tests, tests/cross_engine_e2e.rs). Every other call is `stub_hq.py`'s.
"""
import json
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
done = subprocess.run([sys.executable, os.path.join(here, "stub_hq.py")] + sys.argv[1:], capture_output=True, text=True)
out = done.stdout
if sys.argv[1:] == ["ls", "--json"] and done.returncode == 0:
    path = os.path.join(os.environ["STUB_HQ_HOME"], "harness")
    if os.path.exists(path):
        harness = open(path, encoding="utf-8").read().strip() or "claude"
        rows = json.loads(out)
        for row in rows:
            if row["name"] == "house":
                row["harness"] = harness
        out = json.dumps(rows)
sys.stdout.write(out)
sys.stderr.write(done.stderr)
sys.exit(done.returncode)
