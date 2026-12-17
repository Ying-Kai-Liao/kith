---------------------------- MODULE Steps ----------------------------
(* Sandboxed service steps (design 2026-12-07). One agent. One atomic step = one action.
   Boolean constants switch ONE design rule each, so a broken variant = one cfg line.

   The code (core/kernel/src/steps/), as of verification/steps/drift.sh SYNC:
   - a slot p is one verb process: a timer pass (TimerPass: `kith kernel steps run`), the broker's step_<service>
     (BrokerStepNow: serve.rs step -> run::step_now) or the broker's call_<service> (BrokerCallNow: serve.rs call);
   - TryLock = run::take_lock (flock <state>/steps/<agent>.lock); BusyPass = the lock held: run::kill_overdue kills the
     recorded group past its deadline, then the pass answers busy (serve.rs call does the same);
   - ReadGood = run::snapshot_of (a call reads the snapshot its broker pinned at open: bver); CheckGrant =
     secrets::step_grant's grant test; ReadSecret = its secret read;
   - Spawn = run::spawn_parked: the child is parked in its own group holding the lock (fd 9), run.json {pgid, deadline}
     is written, then the go byte; so the record is atomic with the start (AtomicRecord = TRUE);
   - VerbKill / VerbFinish = run::go_and_wait (kill the group at the deadline, clear the record);
   - VerbCrash on a slot is the verb or the broker dying mid-step or mid-call; its group keeps the lock and the record.
   - vKey = the verb holds the service's key: from ReadSecret (step_grant's secrets in the Job, kept for redacting the
     output) until the Job is dropped after go_and_wait (VerbFinish), or the process dies (VerbCrash). Step_ and call_
     run inside the long-lived broker, so KeepKey there means the broker keeps the key past the call (P6).
   CallRecorded = FALSE is the broker before 2026-12-10: a call (BCall .. BExit) took no lock and wrote no record, so a
   broker that died mid-call (BCrash) left a child no pass could find (P4 fails, row p4_call_unrecorded).
   The 60 s gap between broker steps (serve.rs STEP_GAP) is a rate, not a safety rule: not modelled. Both tools count
   toward the session's call limit (BrokerStepNow, BrokerCallNow and BCall each take one of MaxCalls).
*)
EXTENDS Naturals, FiniteSets

CONSTANTS
  GateA,          \* verb/broker run only a version snapshotted while A was live
  GateRev,        \* ... and snapshotted after an owner review
  ReviewNeedsA,   \* a review only counts (sets the stamp) when A is live
  AEnabled,       \* the owner can make A live at all
  RunFromWC,      \* BROKEN(c): step/broker run the working copy, not the snapshot
  CheckGrantRule, \* the verb/broker check the grant (separate action before the secret read)
  UseFileLock,    \* flock on <state>/steps/<agent>.lock (FALSE = only host memory)
  LockInherited,  \* the step child group inherits the lock fd
  KillOnBusy,     \* busy pass kills a recorded group past its deadline
  AtomicRecord,   \* {pgid,deadline} recorded in the same action as the spawn (design text: after spawn)
  SyncByRev,      \* mark synced = revision read before the push (FALSE: = row's rev now)
  KeepKey,        \* BROKEN: broker keeps the secret after a call
  GuestBroker,    \* BROKEN: broker offered to a guest launch
  BrokerOn,       \* scope switch: FALSE drops the broker from the run (smaller state space)
  CallRecorded,   \* a broker call starts like a step: under the lock, recorded (FALSE: no lock, no record, BROKEN)
  MaxRes, MaxW, MaxNow, D, Passes, MaxCalls, MaxCrash

Slots == {1, 2}                 \* verb process slots (a slot is busy while its verb or its child lives)
WC == MaxRes + 1                \* "the working copy" as a version id
NoRec == [slot |-> 0, dl |-> 0]
BWho == IF GuestBroker THEN {"ownerRun", "guest"} ELSE {"ownerRun"}

VARIABLES
  wcTaint, aLive, reviewed, nres, good, vT, stA, stR,   \* package side
  gph,                                                  \* grant phase 0 never, 1 granted, 2 ungranted
  rev, synced, pushed, fin,                             \* outbox row
  now, passes, flight, crashes, restarts,               \* time, timer passes left, host in-memory flight
  vpc, vorig, vcause, vver, vHold, vgs, vchk, vhost, vKey, \* verb processes
  cst, cKey, cHold, dl, cver, ct, cph, cr, late, ccause, cgs, cchk, rec, \* step children + state file
  bs, bver, bpc, bKey, bct, bcalls, bcause, bchk, bgs,  \* broker
  bOrph, bdl, bLate,                                    \* an unrecorded call child whose broker died, its deadline
  staleRead, staleSpawn, startedBy, guestPosts          \* ghosts

PKG   == <<wcTaint, aLive, reviewed, nres, good, vT, stA, stR>>
ROW   == <<rev, synced, pushed, fin>>
TM    == <<now, passes, flight, crashes, restarts>>
VERB  == <<vpc, vorig, vcause, vver, vHold, vgs, vchk, vhost, vKey>>
CHILD == <<cst, cKey, cHold, dl, cver, ct, cph, cr, late, ccause, cgs, cchk, rec>>
BRK   == <<bs, bver, bpc, bKey, bct, bcalls, bcause, bchk, bgs, bOrph, bdl, bLate>>
GH    == <<staleRead, staleSpawn, startedBy, guestPosts>>
vars  == <<PKG, gph, ROW, TM, VERB, CHILD, BRK, GH>>

TaintOf(v) == IF v = WC THEN wcTaint ELSE vT[v]
Gate(v) == (~GateA \/ stA[v]) /\ (~GateRev \/ stR[v])
ClearFlight(p) == IF vorig[p] = "timer" /\ vhost[p] THEN FALSE ELSE flight

Init ==
  /\ wcTaint \in BOOLEAN            \* unreviewed history since the codex switch
  /\ aLive = FALSE /\ reviewed = FALSE /\ nres = 0 /\ good = 0
  /\ vT = [i \in 1..MaxRes |-> FALSE] /\ stA = vT /\ stR = vT
  /\ gph = 0
  /\ rev = 0 /\ synced = 0 /\ pushed = 0 /\ fin = FALSE
  /\ now = 0 /\ passes = Passes /\ flight = FALSE /\ crashes = 0 /\ restarts = 0
  /\ vpc = [p \in Slots |-> "none"] /\ vorig = [p \in Slots |-> "timer"]
  /\ vcause = [p \in Slots |-> "timer"] /\ vver = [p \in Slots |-> 0]
  /\ vHold = [p \in Slots |-> FALSE] /\ vgs = [p \in Slots |-> 0]
  /\ vchk = [p \in Slots |-> FALSE] /\ vhost = [p \in Slots |-> FALSE] /\ vKey = [p \in Slots |-> FALSE]
  /\ cst = [p \in Slots |-> "none"] /\ cKey = [p \in Slots |-> FALSE]
  /\ cHold = [p \in Slots |-> FALSE] /\ dl = [p \in Slots |-> 0]
  /\ cver = [p \in Slots |-> 0] /\ ct = [p \in Slots |-> FALSE]
  /\ cph = [p \in Slots |-> "none"] /\ cr = [p \in Slots |-> 0]
  /\ late = [p \in Slots |-> 0] /\ ccause = [p \in Slots |-> "timer"]
  /\ cgs = [p \in Slots |-> 0] /\ cchk = [p \in Slots |-> FALSE] /\ rec = NoRec
  /\ bs = FALSE /\ bver = 0 /\ bpc = "idle" /\ bKey = FALSE /\ bct = FALSE
  /\ bcalls = 0 /\ bcause = "ownerRun" /\ bchk = FALSE /\ bgs = 0
  /\ bOrph = FALSE /\ bdl = 0 /\ bLate = 0
  /\ staleRead = FALSE /\ staleSpawn = FALSE /\ startedBy = {} /\ guestPosts = 0

(* ---------------- Run (sandboxed turn) ---------------- *)
RunWrite == /\ rev < MaxW /\ rev' = rev + 1
            /\ UNCHANGED <<PKG, gph, synced, pushed, fin, TM, VERB, CHILD, BRK, GH>>
RunTaint == /\ ~aLive /\ ~wcTaint /\ wcTaint' = TRUE      \* only before package A
            /\ UNCHANGED <<aLive, reviewed, nres, good, vT, stA, stR, gph, ROW, TM, VERB, CHILD, BRK, GH>>
BStart == /\ BrokerOn /\ ~bs /\ (RunFromWC \/ (good # 0 /\ Gate(good)))
          /\ bs' = TRUE /\ bver' = IF RunFromWC THEN WC ELSE good
          /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bpc, bKey, bct, bcalls, bcause, bchk, bgs, bOrph, bdl, bLate, GH>>

(* ---------------- Owner ---------------- *)
Grant   == /\ gph = 0 /\ gph' = 1
           /\ UNCHANGED <<PKG, ROW, TM, VERB, CHILD, BRK, GH>>
Ungrant == /\ gph = 1 /\ gph' = 2
           /\ UNCHANGED <<PKG, ROW, TM, VERB, CHILD, BRK, GH>>
MakeLive == /\ AEnabled /\ ~aLive /\ aLive' = TRUE
            /\ UNCHANGED <<wcTaint, reviewed, nres, good, vT, stA, stR, gph, ROW, TM, VERB, CHILD, BRK, GH>>
Review == /\ (wcTaint \/ ~reviewed)
          /\ wcTaint' = FALSE
          /\ reviewed' = IF ReviewNeedsA THEN (reviewed \/ aLive) ELSE TRUE
          /\ UNCHANGED <<aLive, nres, good, vT, stA, stR, gph, ROW, TM, VERB, CHILD, BRK, GH>>

(* ---------------- Resolve (a launch) ---------------- *)
Resolve == /\ nres < MaxRes
           /\ nres' = nres + 1 /\ good' = nres + 1
           /\ vT' = [vT EXCEPT ![nres + 1] = wcTaint]     \* snapshot inherits taint
           /\ stA' = [stA EXCEPT ![nres + 1] = aLive]
           /\ stR' = [stR EXCEPT ![nres + 1] = reviewed]
           /\ UNCHANGED <<wcTaint, aLive, reviewed, gph, ROW, TM, VERB, CHILD, BRK, GH>>

(* ---------------- Timer / host / failures ---------------- *)
Tick == /\ now < MaxNow /\ now' = now + 1
        /\ UNCHANGED <<PKG, gph, ROW, passes, flight, crashes, restarts, VERB, CHILD, BRK, GH>>
HostRestart == /\ restarts < 1 /\ restarts' = restarts + 1
               /\ flight' = FALSE /\ vhost' = [p \in Slots |-> FALSE]   \* verb processes survive
               /\ UNCHANGED <<PKG, gph, ROW, now, passes, crashes, vpc, vorig, vcause, vver, vHold, vgs, vchk, vKey, CHILD, BRK, GH>>
VerbCrash(p) == /\ crashes < MaxCrash /\ vpc[p] # "none"
                /\ crashes' = crashes + 1
                /\ vpc' = [vpc EXCEPT ![p] = "none"]
                /\ vHold' = [vHold EXCEPT ![p] = FALSE]       \* child (if any) keeps running, and its lock fd
                /\ vKey' = [vKey EXCEPT ![p] = FALSE]          \* the key goes with the process
                /\ flight' = ClearFlight(p)
                /\ UNCHANGED <<PKG, gph, ROW, now, passes, restarts, vorig, vcause, vver, vgs, vchk, vhost, CHILD, BRK, GH>>

(* ---------------- Verb ---------------- *)
TimerPass(p) ==
  /\ passes > 0 /\ ~flight /\ vpc[p] = "none" /\ cst[p] = "none"
  /\ passes' = passes - 1 /\ flight' = TRUE
  /\ vpc' = [vpc EXCEPT ![p] = "try"] /\ vorig' = [vorig EXCEPT ![p] = "timer"]
  /\ vcause' = [vcause EXCEPT ![p] = "timer"] /\ vgs' = [vgs EXCEPT ![p] = gph]
  /\ vhost' = [vhost EXCEPT ![p] = TRUE]
  /\ UNCHANGED <<PKG, gph, ROW, now, crashes, restarts, vver, vHold, vchk, vKey, CHILD, BRK, GH>>

BrokerStepNow(p, who) ==                       \* step_<service>: same locked runner, started by a broker call
  /\ bs /\ bcalls < MaxCalls /\ who \in BWho /\ vpc[p] = "none" /\ cst[p] = "none"
  /\ bcalls' = bcalls + 1
  /\ vpc' = [vpc EXCEPT ![p] = "try"] /\ vorig' = [vorig EXCEPT ![p] = "brk"]
  /\ vcause' = [vcause EXCEPT ![p] = who] /\ vgs' = [vgs EXCEPT ![p] = gph]
  /\ vhost' = [vhost EXCEPT ![p] = FALSE]
  /\ UNCHANGED <<PKG, gph, ROW, TM, vver, vHold, vchk, vKey, CHILD, bs, bver, bpc, bKey, bct, bcause, bchk, bgs, bOrph, bdl, bLate, GH>>

BrokerCallNow(p, who) ==                       \* call_<service> since 2026-12-10: the step's start, from the broker's pin
  /\ CallRecorded /\ bs /\ bcalls < MaxCalls /\ who \in BWho /\ vpc[p] = "none" /\ cst[p] = "none"
  /\ bcalls' = bcalls + 1
  /\ vpc' = [vpc EXCEPT ![p] = "try"] /\ vorig' = [vorig EXCEPT ![p] = "call"]
  /\ vcause' = [vcause EXCEPT ![p] = who] /\ vgs' = [vgs EXCEPT ![p] = gph]
  /\ vhost' = [vhost EXCEPT ![p] = FALSE]
  /\ UNCHANGED <<PKG, gph, ROW, TM, vver, vHold, vchk, vKey, CHILD, bs, bver, bpc, bKey, bct, bcause, bchk, bgs, bOrph, bdl, bLate, GH>>

TryLock(p) ==
  /\ vpc[p] = "try"
  /\ IF UseFileLock /\ (\E q \in Slots : vHold[q] \/ cHold[q])
       THEN vpc' = [vpc EXCEPT ![p] = "busy"] /\ vHold' = vHold
       ELSE vpc' = [vpc EXCEPT ![p] = "lockd"] /\ vHold' = [vHold EXCEPT ![p] = UseFileLock]
  /\ bLate' = IF bOrph /\ now >= bdl THEN bLate + 1 ELSE bLate   \* an unrecorded call child past its deadline: no pass has a record to kill it by
  /\ UNCHANGED <<PKG, gph, ROW, TM, vorig, vcause, vver, vgs, vchk, vhost, vKey, CHILD, bs, bver, bpc, bKey, bct, bcalls, bcause, bchk, bgs, bOrph, bdl, GH>>

GoneEff(p) ==
  /\ cst' = [cst EXCEPT ![p] = "none"] /\ cKey' = [cKey EXCEPT ![p] = FALSE]
  /\ cHold' = [cHold EXCEPT ![p] = FALSE] /\ cph' = [cph EXCEPT ![p] = "none"]
  /\ cr' = [cr EXCEPT ![p] = 0] /\ rec' = IF rec.slot = p THEN NoRec ELSE rec

BusyPass(p) ==
  /\ vpc[p] = "busy"
  /\ late' = [q \in Slots |-> IF cst[q] = "run" /\ vpc[q] = "none" /\ now >= dl[q]   \* orphan past deadline
                              THEN late[q] + 1 ELSE late[q]]
  /\ IF KillOnBusy /\ rec.slot # 0 /\ cst[rec.slot] = "run" /\ now >= rec.dl
       THEN GoneEff(rec.slot)
       ELSE UNCHANGED <<cst, cKey, cHold, cph, cr, rec>>
  /\ vpc' = [vpc EXCEPT ![p] = "none"] /\ flight' = ClearFlight(p)
  /\ UNCHANGED <<PKG, gph, ROW, now, passes, crashes, restarts, vorig, vcause, vver, vHold, vgs, vchk, vhost, vKey,
                 dl, cver, ct, ccause, cgs, cchk, BRK, GH>>

VerbEnd(p) == /\ vpc' = [vpc EXCEPT ![p] = "none"] /\ vHold' = [vHold EXCEPT ![p] = FALSE]
              /\ flight' = ClearFlight(p)

ReadGood(p) ==
  /\ vpc[p] = "lockd"
  /\ IF vorig[p] = "call" \/ RunFromWC \/ (good # 0 /\ Gate(good))
       THEN /\ vver' = [vver EXCEPT ![p] = IF vorig[p] = "call" THEN bver ELSE IF RunFromWC THEN WC ELSE good]
            /\ vpc' = [vpc EXCEPT ![p] = "read"] /\ vHold' = vHold /\ flight' = flight
       ELSE /\ VerbEnd(p) /\ vver' = vver
  /\ UNCHANGED <<PKG, gph, ROW, now, passes, crashes, restarts, vorig, vcause, vgs, vchk, vhost, vKey, CHILD, BRK, GH>>

CheckGrant(p) ==
  /\ vpc[p] = "read"
  /\ IF CheckGrantRule
       THEN IF gph = 1
              THEN vchk' = [vchk EXCEPT ![p] = TRUE] /\ vpc' = [vpc EXCEPT ![p] = "chk"]
                   /\ vHold' = vHold /\ flight' = flight
              ELSE VerbEnd(p) /\ vchk' = vchk
       ELSE vchk' = [vchk EXCEPT ![p] = FALSE] /\ vpc' = [vpc EXCEPT ![p] = "chk"]
            /\ vHold' = vHold /\ flight' = flight
  /\ UNCHANGED <<PKG, gph, ROW, now, passes, crashes, restarts, vorig, vcause, vver, vgs, vhost, vKey, CHILD, BRK, GH>>

ReadSecret(p) ==
  /\ vpc[p] = "chk"
  /\ vpc' = [vpc EXCEPT ![p] = "key"] /\ vKey' = [vKey EXCEPT ![p] = TRUE] /\ staleRead' = (staleRead \/ gph # 1)
  /\ UNCHANGED <<PKG, gph, ROW, TM, vorig, vcause, vver, vHold, vgs, vchk, vhost, CHILD, BRK, staleSpawn, startedBy, guestPosts>>

Spawn(p) ==
  /\ vpc[p] = "key"
  /\ cst' = [cst EXCEPT ![p] = "run"] /\ cKey' = [cKey EXCEPT ![p] = TRUE]
  /\ cHold' = [cHold EXCEPT ![p] = LockInherited /\ UseFileLock]
  /\ dl' = [dl EXCEPT ![p] = now + D] /\ cver' = [cver EXCEPT ![p] = vver[p]]
  /\ ct' = [ct EXCEPT ![p] = TaintOf(vver[p])]            \* program read at exec
  /\ cph' = [cph EXCEPT ![p] = "start"] /\ cr' = [cr EXCEPT ![p] = 0] /\ late' = [late EXCEPT ![p] = 0]
  /\ ccause' = [ccause EXCEPT ![p] = vcause[p]] /\ cgs' = [cgs EXCEPT ![p] = vgs[p]]
  /\ cchk' = [cchk EXCEPT ![p] = vchk[p]]
  /\ rec' = IF AtomicRecord THEN [slot |-> p, dl |-> now + D] ELSE NoRec
  /\ vpc' = [vpc EXCEPT ![p] = IF AtomicRecord THEN "wait" ELSE "spawned"]
  /\ startedBy' = startedBy \cup {vcause[p]} /\ staleSpawn' = (staleSpawn \/ gph # 1)
  /\ UNCHANGED <<PKG, gph, ROW, TM, vorig, vcause, vver, vHold, vgs, vchk, vhost, vKey, BRK, staleRead, guestPosts>>

RecordState(p) ==
  /\ vpc[p] = "spawned"
  /\ rec' = IF cst[p] = "run" THEN [slot |-> p, dl |-> dl[p]] ELSE rec
  /\ vpc' = [vpc EXCEPT ![p] = "wait"]
  /\ UNCHANGED <<PKG, gph, ROW, TM, vorig, vcause, vver, vHold, vgs, vchk, vhost, vKey,
                 cst, cKey, cHold, dl, cver, ct, cph, cr, late, ccause, cgs, cchk, BRK, GH>>

VerbKill(p) ==
  /\ vpc[p] = "wait" /\ cst[p] = "run" /\ now >= dl[p] /\ GoneEff(p)
  /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, dl, cver, ct, late, ccause, cgs, cchk, BRK, GH>>

VerbFinish(p) ==
  /\ vpc[p] = "wait" /\ cst[p] = "none" /\ VerbEnd(p)
  /\ vKey' = [vKey EXCEPT ![p] = KeepKey /\ vorig[p] \in {"call", "brk"}]   \* drop(job); a timer pass exits anyway
  /\ UNCHANGED <<PKG, gph, ROW, now, passes, crashes, restarts, vorig, vcause, vver, vgs, vchk, vhost, CHILD, BRK, GH>>

(* ---------------- Step child: push the outbox ---------------- *)
ChildRead(p) == /\ cst[p] = "run" /\ cph[p] = "start"
                /\ cr' = [cr EXCEPT ![p] = rev] /\ cph' = [cph EXCEPT ![p] = "read"]
                /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, cst, cKey, cHold, dl, cver, ct, late, ccause, cgs, cchk, rec, BRK, GH>>
ChildPush(p) == /\ cst[p] = "run" /\ cph[p] = "read"
                /\ pushed' = IF cr[p] > pushed THEN cr[p] ELSE pushed
                /\ cph' = [cph EXCEPT ![p] = "pushed"]
                /\ UNCHANGED <<PKG, gph, rev, synced, fin, TM, VERB, cst, cKey, cHold, dl, cver, ct, cr, late, ccause, cgs, cchk, rec, BRK, GH>>
ChildMark(p) == /\ cst[p] = "run" /\ cph[p] = "pushed"
                /\ synced' = IF SyncByRev THEN cr[p] ELSE rev
                /\ fin' = (fin \/ (synced' = MaxW /\ rev = MaxW))
                /\ cph' = [cph EXCEPT ![p] = "marked"]
                /\ UNCHANGED <<PKG, gph, rev, pushed, TM, VERB, cst, cKey, cHold, dl, cver, ct, cr, late, ccause, cgs, cchk, rec, BRK, GH>>
ChildExit(p) == /\ cst[p] = "run" /\ GoneEff(p)           \* normal exit or failure at any point
                /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, dl, cver, ct, late, ccause, cgs, cchk, BRK, GH>>

(* ---------------- Broker: per call ---------------- *)
BCall(who) == /\ ~CallRecorded /\ bs /\ bpc = "idle" /\ ~bOrph /\ bcalls < MaxCalls /\ who \in BWho
              /\ bcalls' = bcalls + 1 /\ bpc' = "try" /\ bcause' = who /\ bgs' = gph
              /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bKey, bct, bchk, bOrph, bdl, bLate, GH>>
BCheck == /\ bpc = "try"
          /\ IF CheckGrantRule
               THEN IF gph = 1 THEN bchk' = TRUE /\ bpc' = "gchk" ELSE bchk' = bchk /\ bpc' = "idle"
               ELSE bchk' = FALSE /\ bpc' = "gchk"
          /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bKey, bct, bcalls, bcause, bgs, bOrph, bdl, bLate, GH>>
BRead == /\ bpc = "gchk" /\ bKey' = TRUE /\ bpc' = "key" /\ staleRead' = (staleRead \/ gph # 1)
         /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bct, bcalls, bcause, bchk, bgs, bOrph, bdl, bLate, staleSpawn, startedBy, guestPosts>>
BSpawn == /\ bpc = "key" /\ bpc' = "run" /\ bct' = TaintOf(bver) /\ bdl' = now + D
          /\ startedBy' = startedBy \cup {bcause} /\ staleSpawn' = (staleSpawn \/ gph # 1)
          /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bKey, bcalls, bcause, bchk, bgs, bOrph, bLate, staleRead, guestPosts>>
BExit == /\ bpc = "run" /\ bpc' = "idle" /\ bKey' = KeepKey
         /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bct, bcalls, bcause, bchk, bgs, bOrph, bdl, bLate, GH>>
BCrash == /\ bpc = "run" /\ ~bOrph /\ crashes < MaxCrash        \* the broker dies mid-call; its child (own group) runs on
          /\ crashes' = crashes + 1 /\ bpc' = "idle" /\ bKey' = FALSE /\ bOrph' = TRUE
          /\ UNCHANGED <<PKG, gph, ROW, now, passes, flight, restarts, VERB, CHILD, bs, bver, bct, bcalls, bcause, bchk, bgs, bdl, bLate, GH>>
BOrphExit == /\ bOrph /\ bOrph' = FALSE                       \* the orphaned call child ends by itself, any time
             /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, bs, bver, bpc, bKey, bct, bcalls, bcause, bchk, bgs, bdl, bLate, GH>>

(* ---------------- Guest: no broker, no verb; it only posts text ---------------- *)
GuestPost == /\ guestPosts < 2 /\ guestPosts' = guestPosts + 1
             /\ UNCHANGED <<PKG, gph, ROW, TM, VERB, CHILD, BRK, staleRead, staleSpawn, startedBy>>

Next ==
  \/ RunWrite \/ RunTaint \/ BStart \/ Grant \/ Ungrant \/ MakeLive \/ Review \/ Resolve
  \/ Tick \/ HostRestart \/ GuestPost \/ BCheck \/ BRead \/ BSpawn \/ BExit \/ BCrash \/ BOrphExit
  \/ \E w \in BWho : BCall(w)
  \/ \E p \in Slots :
       \/ TimerPass(p) \/ TryLock(p) \/ BusyPass(p) \/ ReadGood(p) \/ CheckGrant(p) \/ ReadSecret(p)
       \/ Spawn(p) \/ RecordState(p) \/ VerbKill(p) \/ VerbFinish(p) \/ VerbCrash(p)
       \/ ChildRead(p) \/ ChildPush(p) \/ ChildMark(p) \/ ChildExit(p)
       \/ \E w \in BWho : BrokerStepNow(p, w) \/ BrokerCallNow(p, w)

Spec == Init /\ [][Next]_vars

(* ---------------- Properties (as invariants) ---------------- *)
P1 == (\A p \in Slots : cKey[p] => ~ct[p]) /\ (bpc = "run" => ~bct)
P2lit  == (\A p \in Slots : cst[p] = "run" => cgs[p] # 2) /\ (bpc = "run" => bgs # 2)   \* grant already gone at step start
P2weak == (\A p \in Slots : cst[p] = "run" => cchk[p]) /\ (bpc = "run" => bchk)          \* grant seen true at the check
P2strong == ~staleRead                                                                   \* no key read without a grant
P3 == Cardinality({p \in Slots : cst[p] = "run"}) <= 1
P4 == (\A p \in Slots : cst[p] = "run" => late[p] = 0) /\ (bOrph => bLate = 0)   \* no child runs on past a pass after its deadline
P5 == synced <= pushed
P5q == (fin /\ ~(\E p \in Slots : cst[p] = "run" /\ cph[p] \in {"read", "pushed"} /\ cr[p] < MaxW)) => synced = MaxW
P6 == (bKey => bpc \in {"key", "run"}) /\ (\A p \in Slots : vKey[p] => vpc[p] \in {"key", "spawned", "wait"})
P7 == startedBy \subseteq {"timer", "ownerRun"}
=======================================================================
