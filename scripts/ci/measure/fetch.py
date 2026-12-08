# usage: fetch.py [since] [until] [out.json]
# since/until are ISO times for the run creation window (default: baseline start, no end).
import json, subprocess, sys
repo = "Ying-Kai-Liao/kith"
since = sys.argv[1] if len(sys.argv) > 1 else "2026-12-03"
until = sys.argv[2] if len(sys.argv) > 2 else ""
outp = sys.argv[3] if len(sys.argv) > 3 else "runs.json"
window = f">={since}" if not until else f"{since}..{until}"
def api(p):
    return json.loads(subprocess.check_output(["gh","api",p]))
out = {}
for wf in ("ci.yml","screens.yml","windows-e2e.yml"):
    runs=[]
    page=1
    while True:
        got = api(f"repos/{repo}/actions/workflows/{wf}/runs?per_page=100&page={page}&created={window}")["workflow_runs"]
        runs += got
        if len(got) < 100: break
        page += 1
    for r in runs:
        if r["status"]!="completed": continue
        r["_jobs"]=api(f"repos/{repo}/actions/runs/{r['id']}/jobs?per_page=100&filter=latest")["jobs"]
    out[wf]=runs
json.dump(out, open(outp,"w"))
print({k:len(v) for k,v in out.items()})
