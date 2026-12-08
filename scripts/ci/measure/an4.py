# usage: an4.py runs.json
# Per batch run of ci.yml: wall clock, the job that finished last (critical path), its queue and run
# time, and the wall clock if every macOS queue wait were zero (the self-hosted-runner case).
import json, statistics as st, sys
from datetime import datetime
d = json.load(open(sys.argv[1] if len(sys.argv) > 1 else "runs.json"))
T = lambda s: datetime.fromisoformat(s.replace("Z", "+00:00"))
def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p * (len(xs) - 1))))] if xs else None
rows = []
for r in d["ci.yml"]:
    if r["status"] != "completed" or not (r["head_branch"] or "").startswith("flow/batch-"): continue
    jobs = [j for j in r["_jobs"] if j["started_at"] and j["completed_at"] and j["conclusion"] != "skipped" and j["name"] != "ci"]
    if not jobs: continue
    start = T(r["run_started_at"])
    last = max(jobs, key=lambda j: T(j["completed_at"]))
    wall = (T(last["completed_at"]) - start).total_seconds() / 60
    q = (T(last["started_at"]) - T(last["created_at"])).total_seconds() / 60
    run = (T(last["completed_at"]) - T(last["started_at"])).total_seconds() / 60
    # wall clock with no macOS queue: latest finish of each job, minus its own queue if macOS
    def fin(j):
        e = (T(j["completed_at"]) - start).total_seconds() / 60
        if any("macos" in l for l in j["labels"]):
            e -= (T(j["started_at"]) - T(j["created_at"])).total_seconds() / 60
        return e
    nq = max(fin(j) for j in jobs)
    macq = sum((T(j["started_at"]) - T(j["created_at"])).total_seconds() / 60 for j in jobs if any("macos" in l for l in j["labels"]))
    rows.append((wall, r["run_number"], r["conclusion"], last["name"].split(" (")[0], q, run, nq, macq))
rows.sort(reverse=True)
print("wall  run#   concl    critical job          queue  run   wall_no_macq  mac_queue_min_total")
for w, n, c, nm, q, ru, nq, mq in rows:
    print(f"{w:5.1f} {n:5d} {c:8s} {nm:20s} {q:5.1f} {ru:5.1f} {nq:8.1f} {mq:8.1f}")
ws = [x[0] for x in rows]; nqs = [x[6] for x in rows]; mqs = [x[7] for x in rows]
print(f"n={len(rows)} wall med={st.median(ws):.1f} p90={pct(ws, .9):.1f}; no-macOS-queue med={st.median(nqs):.1f} p90={pct(nqs, .9):.1f}; macOS queue min per batch med={st.median(mqs):.1f} mean={st.mean(mqs):.1f}")
