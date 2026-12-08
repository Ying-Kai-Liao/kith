import json, statistics as st
from datetime import datetime
d=json.load(open(__import__("sys").argv[1] if len(__import__("sys").argv)>1 else "runs.json"))
T=lambda s: datetime.fromisoformat(s.replace("Z","+00:00")) if s else None
def pct(xs,p):
    xs=sorted(xs); 
    return xs[min(len(xs)-1,int(round(p*(len(xs)-1))))] if xs else None
def show(name,xs):
    xs=[x for x in xs if x is not None]
    if xs: print(f"  {name:38s} n={len(xs):3d} med={st.median(xs):6.1f} p90={pct(xs,.9):6.1f} max={max(xs):6.1f}")
for wf,runs in d.items():
    print("==",wf)
    cats={}
    for r in runs:
        if r["status"]!="completed" or not r.get("_jobs"): continue
        ev=r["event"]; hb=r["head_branch"] or ""
        c = "batch" if hb.startswith("flow/batch-") else ("main-push" if ev=="push" else ev)
        jobs=[j for j in r["_jobs"] if j["started_at"] and j["conclusion"] not in ("skipped",)]
        if not jobs: continue
        start=T(r["run_started_at"]); end=max(T(j["completed_at"]) for j in jobs if j["completed_at"])
        wall=(end-start).total_seconds()/60
        cats.setdefault(c,{"wall":[],"concl":[]})
        cats[c]["wall"].append(wall); cats[c]["concl"].append(r["conclusion"])
        for j in jobs:
            if not j["completed_at"]: continue
            lab=",".join(j["labels"])
            os="mac" if "macos" in lab else ("win" if "windows" in lab else "linux")
            q=(T(j["started_at"])-T(j["created_at"])).total_seconds()/60
            run=(T(j["completed_at"])-T(j["started_at"])).total_seconds()/60
            if run<0.05: continue
            cats[c].setdefault("q_"+os,[]).append(q); cats[c].setdefault("r_"+os,[]).append(run)
            nm=j["name"].split(" (")[0]
            cats[c].setdefault("job:"+nm,[]).append((q,run,j["conclusion"]))
    for c,v in cats.items():
        from collections import Counter
        print(f" [{c}] runs={len(v['wall'])} concl={dict(Counter(v['concl']))}")
        show("wall-clock (min)",v["wall"])
        for k in sorted(v):
            if k.startswith(("q_","r_")): show(k,v[k])
        for k in sorted(v):
            if k.startswith("job:"):
                qs=[a for a,b,cc in v[k]]; rs=[b for a,b,cc in v[k]]; fails=sum(1 for a,b,cc in v[k] if cc=="failure")
                print(f"    {k[4:]:28s} n={len(rs):3d} q_med={st.median(qs):5.1f} q_p90={pct(qs,.9):5.1f} run_med={st.median(rs):5.1f} run_p90={pct(rs,.9):5.1f} fail={fails}")
