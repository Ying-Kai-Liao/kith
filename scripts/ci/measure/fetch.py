import json, subprocess, sys
repo = "Ying-Kai-Liao/kith"
def api(p):
    return json.loads(subprocess.check_output(["gh","api",p]))
out = {}
for wf, n in (("ci.yml",3),("screens.yml",1),("windows-e2e.yml",1)):
    runs=[]
    for page in range(1,n+1):
        runs += api(f"repos/{repo}/actions/workflows/{wf}/runs?per_page=100&page={page}&created=>=2026-12-03")["workflow_runs"]
    for r in runs:
        if r["status"]!="completed": continue
        r["_jobs"]=api(f"repos/{repo}/actions/runs/{r['id']}/jobs?per_page=100&filter=latest")["jobs"]
    out[wf]=runs
json.dump(out, open("runs.json","w"))
print({k:len(v) for k,v in out.items()})
