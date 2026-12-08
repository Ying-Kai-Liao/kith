import json
from datetime import datetime
from collections import defaultdict, Counter
d=json.load(open(__import__("sys").argv[1] if len(__import__("sys").argv)>1 else "runs.json"))
T=lambda s: datetime.fromisoformat(s.replace("Z","+00:00"))
mins=defaultdict(float); days=set()
for wf,runs in d.items():
    for r in runs:
        hb=r["head_branch"] or ""; ev=r["event"]
        c="batch" if hb.startswith("flow/batch-") else ("main-push" if ev=="push" else ev)
        for j in r.get("_jobs") or []:
            if not (j["started_at"] and j["completed_at"]): continue
            if not any("macos" in l for l in j["labels"]): continue
            m=(T(j["completed_at"])-T(j["started_at"])).total_seconds()/60
            mins[(wf,c,j["name"].split(" (")[0])]+=m; days.add(j["started_at"][:10])
print("days",sorted(days))
tot=sum(mins.values())
for k,v in sorted(mins.items(),key=lambda x:-x[1]): print(f"{v:7.0f} {100*v/tot:4.1f}% {k}")
print("total macOS min",round(tot))
# batch attempts and failed jobs
ci=d["ci.yml"]
att=[r["run_attempt"] for r in ci if (r["head_branch"] or "").startswith("flow/batch-")]
print("batch run_attempt dist",Counter(att))
fj=Counter()
for r in ci:
    if (r["head_branch"] or "").startswith("flow/batch-"):
        for j in r.get("_jobs") or []:
            if j["conclusion"]=="failure" and j["name"]!="ci": fj[j["name"]]+=1
print("batch failed jobs",fj.most_common(20))
# batches per batch branch (runs per head_branch)
hb=Counter(r["head_branch"] for r in ci if (r["head_branch"] or "").startswith("flow/batch-"))
print("runs per batch branch",Counter(hb.values()))
