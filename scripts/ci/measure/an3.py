import json, statistics as st
from datetime import datetime
from collections import defaultdict
d=json.load(open(__import__("sys").argv[1] if len(__import__("sys").argv)>1 else "runs.json"))
T=lambda s: datetime.fromisoformat(s.replace("Z","+00:00"))
for wf,names in (("ci.yml",("ios","desktop","host-e2e","host-checks","windows")),("screens.yml",("ios","ios-build"))):
  for nm in names:
    steps=defaultdict(list)
    for r in d[wf]:
        for j in r.get("_jobs") or []:
            if j["name"].split(" (")[0]!=nm or j["conclusion"]!="success": continue
            for s in j.get("steps") or []:
                if s.get("started_at") and s.get("completed_at"):
                    steps[s["name"]].append((T(s["completed_at"])-T(s["started_at"])).total_seconds()/60)
    print("==",wf,nm)
    for k,v in steps.items():
        if st.median(v)>0.3: print(f"   {st.median(v):5.1f} {k[:90]}")
