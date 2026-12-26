---------------------------- MODULE TurnStart ----------------------------
(***************************************************************************)
(* The host's turn-start loop with accounts: the protocol designed by the  *)
(* architect (account-switch-stable), checked BEFORE the host is coded.    *)
(* One agent, one conversation, one user message, a chain of accounts      *)
(* 1..NA (symmetric; EngOf says which sessions an account can load).       *)
(*                                                                         *)
(* Why a module of its own and not RoomBind: RoomBind has one account per  *)
(* conversation and models which session a room turn prompts and who names *)
(* it. This module models the loop around it (which account, which        *)
(* process, give-ups, bounds, parking) and keeps the session side only as  *)
(* far as the loop needs it. RoomBind stays the model of the bind rules.   *)
(*                                                                         *)
(* THE PROTOCOL                                                            *)
(*  Core hostclaim.turn {account, accountElse}: after revoked / stopped /  *)
(*  held and before the session bind, it refuses `account` (as data,      *)
(*  nothing written, the turn stays queued) only if that account is out in *)
(*  the core's view or ran out on this turn, and some entry of            *)
(*  accountElse is neither.                                                *)
(*  Host, per start:                                                       *)
(*   1 a process P on the first account not in skip (a host-only mark `hm` *)
(*     is a preference: used only when nothing else is left), the lane's  *)
(*     session S loaded, else one new session (a session never prompted   *)
(*     has no transcript: it cannot load in another process);              *)
(*   2 enqueue, claim(A, S, accountElse = chain minus skip minus A),      *)
(*     lock, redeem;                                                       *)
(*   3 account refused: skip += A, go to 1. Process gone: exit, go to 1.  *)
(*     `have` (another session is bound): load it, or rebind the one P    *)
(*     has;                                                                *)
(*   4 sync under the claim: a moved session is loaded again in the same  *)
(*     P; if that fails the claim is given up (Left, P alive) and go to 1;*)
(*   5 just before the prompt the host checks the claim answer (running,  *)
(*     names S, P's pid and A) and saves the send record "sending"; no    *)
(*     core call marks the turn (the architect's ruling: redeemedBefore   *)
(*     cancels a redeemed turn whose host is gone, and no host begins a   *)
(*     turn it does not remember; row ts-broken-rebegin is the host that  *)
(*     would). A host crash drops the item and shows what the send record *)
(*     says: starting = "wasn't sent", sending = "may not have been      *)
(*     sent", received = "resumed" (the engine outlives the host).        *)
(*  The rebind names the session it replaces (`rebind: true, replaces`):  *)
(*  bound to it: rebind; bound to another: refuse with that `have`; none: *)
(*  insert. A wake sends no rebind (Keep): no row, answered with the      *)
(*  session it offered.                                                    *)
(*  Bounds per start: account refusals < chain length, process gone <= 2, *)
(*  session refusals <= 2, session moves <= 2. Past one the turn parks    *)
(*  (no prompt) and starts over after a backoff.                          *)
(*  A limit hit at the prompt (the engine refuses: the account is out):    *)
(*  the exit report makes the core record the account on this turn (ran), *)
(*  the host skips it; with no account left the host posts one notice.    *)
(*                                                                         *)
(* Both ways an account goes out are separate steps, for either account:   *)
(*  HostMark   host only (95% usage): the host prefers another account,   *)
(*             the core is not told and must still accept what is sent;   *)
(*  GoOut + Learn / HostLearn / the limit hit: a real out (rate limit):   *)
(*             the core learns it from an exit report or its own view, the*)
(*             host from a refusal or its own view, at different moments.  *)
(*                                                                         *)
(* NOT SHIPPED: no file in drift.sh covers this module yet; the host       *)
(* package moves SYNC and the file list.                                   *)
(*                                                                         *)
(* Known gaps: the writer lock is the claim (writer-lock models the lock); *)
(* Stop / CoreEnds / Reap do not happen while the engine writes; check and *)
(* send at step 5 are one step; a limit that hits after the prompt was     *)
(* taken (threads: FailoverReclaims); the off-turn turn (empty            *)
(* accountElse, any answer but Running stops the process) is a defensive   *)
(* rule no action here reaches; one conversation, so a rebind is never     *)
(* refused as held elsewhere (RoomBind has that); the core's view of an    *)
(* account is never wrong in the other direction (out while usable).       *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    NA, NS, NP, NT,          \* accounts, session ids, process ids, turn ids
    Split,                   \* accounts 1..Split are on engine 1, the rest on engine 2 (Split = NA: one engine)
    Safe,                    \* accounts that never go out
    MaxOuts, MaxRec, MaxDeaths, MaxStops, MaxTerm, MaxEnds, MaxCrash, MaxLost, MaxMoves, MaxLoadFail, MaxMarks, MaxLearn,
    InitBound,               \* 0: no session bound; 1: session 1 is bound (InitTx: it has a transcript; InitEng: its engine)
    InitTx, InitEng,
    Keep,                    \* TRUE: room turn / pulled schedule (turn id kept over a give-up). FALSE: plain (cancelled, new turn)
    Bounded,                 \* the per-start bounds; FALSE: the loop has none (the shipped host)
    CorePicks,               \* BROKEN (shipped): the core picks the account and ignores the one sent
    RestartSame,             \* BROKEN (shipped): a claim naming another account than P's restarts the same launch (skip unchanged)
    ReloadAlwaysNew,         \* BROKEN (shipped): a session refusal always makes a new session, even when the bound one loads
    Step5,                   \* "full" (session, pid, account) | "nopid" (session only) | "none"
    ReplaceUnderClaim,       \* BROKEN: a sync that finds P gone replaces it under the claim instead of giving the claim up
    CanRebind,               \* the host may send a rebind (an older wake sends none)
    RebindCas,               \* the rebind names the session it replaces and the core moves the binding only if that is still bound.
                             \* FALSE (broken): a bare `rebind=true`, taken at the host's word
    Idempotent,              \* the core answers a repeated claim of the same claim with that claim
    Rebegin,                 \* BROKEN: a host that finds its item after a crash begins it again, and the core requeues a redeemed turn
                             \* (today redeemedBefore cancels it and no host pulls a turn it does not remember)
    Wake,                    \* the turn is a wake: no bind, no refusal on the session, answered with the session it offered
    WakeInserts,             \* BROKEN: a wake inserts the lane's session as the conversation's row
    Owner, InitWide, NewWide, MaxWiden,
    NeedsHistory,            \* a turn that needs its history (the resume of interrupted work)
    HistCheck,               \* "late": the check is just before the prompt, after the last load. "early" (BROKEN): before the first claim only
    Pulled,                  \* the turn was queued by the core (schedule, wake): the host cannot make a new turn for it
    WakeClears,              \* BROKEN: a wake's begin clears the host's "the next begin may rebind" flag
    MaxWake,                 \* a wake begins between two turns
    ReplPerLoad,             \* BROKEN: the replacement of a too-wide session is remembered per load, and the new one is offered without `replaces`
    ReplaceHeld,             \* BROKEN: the process is replaced while the claim is still held
    MaxLane,                 \* another lane of the same conversation (or a terminal) moves the binding to a session of its own
    SoftMark                 \* TRUE: a host-only mark is a preference. FALSE (broken): the host treats it as a skip

Chain == 1..NA
WS == CASE NewWide = "no" -> {FALSE} [] NewWide = "maybe" -> BOOLEAN [] OTHER -> {TRUE}
EngOf == [a \in 1..NA |-> IF a <= Split THEN 1 ELSE 2]
Ids == 1..NS
Pids == 1..NP
Engs == {EngOf[a] : a \in Chain}
Min(S) == CHOOSE a \in S : \A b \in S : a <= b

VARIABLE st

Alive(s, p) == p /= 0 /\ p \notin s.dead
Loadable(s, x, p, a) == s.mb[x] = p \/ (s.tx[x] /\ s.eng[x] = EngOf[a])
Used(s) == {x \in Ids : s.mb[x] /= 0 \/ s.tx[x] \/ x = s.cb \/ x = s.hs \/ x = s.pl}
Ours(s) == s.cl = "run" /\ s.clP = s.pp

\* The claim ends, the turn stays queued (an exit before the prompt, a park).
\* A claim the host ends before the prompt was written keeps the turn queued.
Unclaim(s) == [s EXCEPT !.cl = "none", !.rd = FALSE,
                        !.ts = IF s.ts = "cancelled" \/ s.ts = "done" THEN s.ts
                               ELSE IF s.ts = "active" THEN "queued" ELSE s.ts]
Release(s) == IF Ours(s) THEN Unclaim(s) ELSE s
\* Left: the claim given up with the process alive. A room turn or pulled schedule keeps its turn id; a plain turn is cancelled
\* and the message makes a new turn.
LeftOK(s) == Keep \/ ~Ours(s) \/ s.tid < NT
Left(s) == IF Keep \/ ~Ours(s) THEN Release(s)
           ELSE IF Pulled THEN [Unclaim(s) EXCEPT !.ts = "cancelled", !.endk = "lostid"]   \* the turn id is lost: nothing can begin it again
           ELSE [Unclaim(s) EXCEPT !.ts = "none", !.tid = @ + 1, !.ran = {}, !.sn = FALSE, !.nrp = 0, !.repl = 0]
Park(s) == [Release(s) EXCEPT !.hp = "park", !.ev = @ \cup {<<"parked", 0>>}]
Over(c, b) == Bounded /\ c >= b
Pick(s) == LET c == Chain \ s.skip IN
           IF c = {} THEN 0
           ELSE LET u == c \ s.hm IN IF u = {} THEN Min(c) ELSE Min(u)
Else(s) == (Chain \ s.skip) \ {s.pa}
Refuses(s) == (s.pa \in s.out \/ s.pa \in s.ran) /\ \E x \in Else(s) : x \notin s.out /\ x \notin s.ran
CoreAccount(s) == IF CorePicks
                  THEN (IF Chain \ (s.out \cup s.ran) = {} THEN 1 ELSE Min(Chain \ (s.out \cup s.ran)))
                  ELSE s.pa
RbArg(s) == IF s.rb /= 0 THEN s.rb ELSE s.rpl
RebindOk(s) == CanRebind /\ RbArg(s) /= 0 /\ (~RebindCas \/ RbArg(s) = s.cb)
Held(s) == s.cl = "term" \/ (s.cl = "run" /\ ~(Idempotent /\ s.clP = s.pp /\ s.clS = s.pl /\ s.clA = CoreAccount(s)))

Init == st = [
    tOut |-> {}, out |-> {}, ran |-> {}, ts |-> "none", tid |-> 1, sn |-> FALSE,
    cl |-> "none", clS |-> 0, clP |-> 0, clA |-> 0, rd |-> FALSE, cb |-> InitBound,
    tx |-> [s \in Ids |-> s = 1 /\ InitBound = 1 /\ InitTx],
    eng |-> [s \in Ids |-> InitEng], mb |-> [s \in Ids |-> 0],
    rec |-> "starting", nlane |-> 0, rpl |-> 0, dr |-> {}, nwake |-> 0, nclaimed |-> 0, nrp |-> 0, repl |-> 0, ret |-> "enq", nwiden |-> 0,
    wd |-> [s \in Ids |-> s = 1 /\ InitBound = 1 /\ InitWide], lastp |-> IF InitBound = 1 /\ InitTx THEN 1 ELSE 0,
    hp |-> "ens", skip |-> {}, hm |-> {}, nrf |-> 0, npg |-> 0, nsr |-> 0, nsm |-> 0, rb |-> 0,
    pp |-> 0, pa |-> 0, pl |-> 0, hs |-> 0, dead |-> {}, nxt |-> 1, mk |-> [p \in Pids |-> 0], wr |-> "none",
    took |-> 0, notices |-> 0, endk |-> "none", viol |-> {}, ev |-> {},
    nouts |-> 0, nrec |-> 0, nded |-> 0, nstop |-> 0, nterm |-> 0, nend |-> 0, ncr |-> 0, nlost |-> 0,
    nmv |-> 0, nlf |-> 0, nmark |-> 0]

\* ------------------------------------------------------------------ host
\* 1a. a process on the first account not in skip. With none left: one notice.
EnsureProc ==
    /\ st.hp = "ens"
    /\ LET p == Pick(st) IN
       \/ /\ p = 0
          /\ st' = [st EXCEPT !.hp = "end", !.notices = @ + 1, !.endk = "noticed", !.ts = "done", !.ev = @ \cup {<<"noticed", 0>>}]
       \/ /\ p /= 0 /\ Alive(st, st.pp) /\ st.pa = p
          /\ st' = [st EXCEPT !.hp = "ens2", !.rb = 0]
       \/ /\ p /= 0 /\ ~(Alive(st, st.pp) /\ st.pa = p) /\ st.nxt > NP
          /\ st' = Park(st)
       \/ /\ p /= 0 /\ ~(Alive(st, st.pp) /\ st.pa = p) /\ st.nxt <= NP
          /\ st' = [st EXCEPT !.dead = IF Alive(st, st.pp) THEN @ \cup {st.pp} ELSE @,
                              !.pp = st.nxt, !.nxt = @ + 1, !.pa = p, !.pl = 0, !.hp = "ens2", !.rb = 0]

\* 1b. the lane's session loaded in P if it loads there, else one new session (once per process).
EnsureSession ==
    /\ st.hp = "ens2"
    /\ \/ /\ ~Alive(st, st.pp)
          /\ IF Over(st.npg, 2) THEN st' = Park(st)
             ELSE st' = [st EXCEPT !.hp = "ens", !.npg = @ + 1, !.ev = @ \cup {<<"gone", 0>>}]
       \/ /\ Alive(st, st.pp) /\ st.hs /= 0 /\ Loadable(st, st.hs, st.pp, st.pa)
          /\ IF HistCheck = "early" /\ NeedsHistory /\ st.nclaimed = 0 /\ st.lastp /= 0 /\ st.hs /= st.lastp
             THEN st' = [Release(st) EXCEPT !.hp = "end", !.endk = "nohistory", !.rec = "none", !.ev = @ \cup {<<"nohistory", 0>>}]
             ELSE st' = [st EXCEPT !.pl = st.hs, !.hp = "wchk", !.ret = "enq"]
       \/ /\ Alive(st, st.pp) /\ ~(st.hs /= 0 /\ Loadable(st, st.hs, st.pp, st.pa))
          /\ \E f \in Ids \ Used(st), w \in WS :
               st' = [st EXCEPT !.pl = f, !.hs = f, !.hp = "wchk", !.ret = "enq", !.wd[f] = w, !.mb[f] = st.pp, !.eng[f] = EngOf[st.pa],
                                !.mk[st.pp] = @ + 1,
                                !.viol = IF st.mk[st.pp] >= 1 THEN @ \cup {"second"} ELSE @]

\* 2a. enqueue is keyed by the message: a repeat finds the turn as it is.
Enqueue ==
    /\ st.hp = "enq"
    /\ IF st.ts = "cancelled"
       THEN st' = [st EXCEPT !.hp = "end", !.endk = IF @ = "lostid" THEN @ ELSE "stopped", !.ev = @ \cup {<<"stopped", 0>>}]
       ELSE IF st.ts = "done"
       THEN st' = [st EXCEPT !.hp = "end", !.endk = IF st.took > 0 THEN "prompted" ELSE "noticed", !.ev = @ \cup {<<"alreadydone", 0>>}]
       ELSE st' = [st EXCEPT !.hp = "clm", !.ts = IF @ = "none" THEN "queued" ELSE @]

\* 2b. claim(A, S, accountElse, rebind) and the core's answer.
Claim ==
    /\ st.hp = "clm"
    /\ \/ /\ st.ts \in {"cancelled", "done"}
          /\ st' = [st EXCEPT !.hp = "end", !.endk = IF st.ts = "cancelled" THEN (IF st.endk = "lostid" THEN "lostid" ELSE "stopped") ELSE IF st.took > 0 THEN "prompted" ELSE "noticed",
                              !.ev = @ \cup {<<"stopped", 0>>}]
       \/ /\ st.ts \in {"queued", "active"} /\ ~Held(st)
          /\ \/ \* the account is refused: data, nothing written
                /\ ~CorePicks /\ Refuses(st)
                /\ IF Over(st.nrf, NA - 1) THEN st' = Park(st)
                   ELSE st' = [st EXCEPT !.hp = "ens", !.rb = 0, !.skip = @ \cup {st.pa}, !.nrf = @ + 1, !.ev = @ \cup {<<"refused", st.pa>>}]
             \/ \* `have`: another session is bound; load it, or keep P's and rebind
                /\ ~(~CorePicks /\ Refuses(st))
                /\ ~Wake /\ st.cb /= 0 /\ st.cb /= st.pl /\ ~RebindOk(st)
                /\ IF Over(st.nsr, 2) THEN st' = Park(st)
                   ELSE IF ReloadAlwaysNew
                   THEN \E f \in Ids \ Used(st), w \in WS :
                          st' = [st EXCEPT !.nsr = @ + 1, !.pl = f, !.hs = f, !.rb = st.cb, !.wd[f] = w, !.mb[f] = st.pp, !.eng[f] = EngOf[st.pa],
                                           !.mk[st.pp] = @ + 1, !.ev = @ \cup {<<"have", 0>>},
                                           !.viol = IF st.mk[st.pp] >= 1 THEN @ \cup {"second"} ELSE @]
                   ELSE IF Loadable(st, st.cb, st.pp, st.pa)
                   THEN st' = [st EXCEPT !.nsr = @ + 1, !.pl = st.cb, !.hs = st.cb, !.rb = 0, !.hp = "wchk", !.ret = "clm", !.ev = @ \cup {<<"have", 0>>}]
                   ELSE st' = [st EXCEPT !.nsr = @ + 1, !.rb = IF CanRebind THEN st.cb ELSE 0, !.ev = @ \cup {<<"have", 0>>}]
             \/ \* the claim: bind (or rebind) in its transaction; a lost reply leaves the claim there
                /\ ~(~CorePicks /\ Refuses(st))
                /\ ~(~Wake /\ st.cb /= 0 /\ st.cb /= st.pl /\ ~RebindOk(st))
                /\ LET b == [st EXCEPT !.cb = IF Wake THEN (IF WakeInserts /\ st.cb = 0 THEN st.pl ELSE st.cb) ELSE st.pl,
                                       !.viol = IF Wake /\ WakeInserts /\ st.cb = 0 THEN @ \cup {"wakerow"} ELSE @, !.cl = "run", !.clS = st.pl, !.clP = st.pp, !.clA = CoreAccount(st),
                                       !.ts = "active", !.nclaimed = 1, !.rd = IF st.cl = "run" THEN @ ELSE FALSE,
                                       !.ev = IF ~Wake /\ st.cb /= 0 /\ st.cb /= st.pl THEN @ \cup {<<"rebound", 0>>} ELSE @] IN
                   \/ /\ st.nlost < MaxLost
                      /\ st' = [b EXCEPT !.nlost = @ + 1, !.ev = @ \cup {<<"lostreply", 0>>}]
                   \/ /\ CoreAccount(st) = st.pa
                      /\ st' = [b EXCEPT !.hp = "red", !.rb = 0, !.rpl = 0]
                   \/ /\ CoreAccount(st) /= st.pa /\ LeftOK(b)
                      \* the claim names another account than P's: the host gives it up and restarts
                      /\ st' = [Left(b) EXCEPT !.hp = "ens", !.rb = 0, !.rpl = 0, !.skip = IF RestartSame THEN @ ELSE @ \cup {st.pa},
                                               !.ev = @ \cup {<<"mismatch", 0>>}]

\* 3. lock and redeem
Redeem ==
    /\ st.hp = "red"
    /\ \/ /\ ~(Ours(st) /\ st.ts = "active")
          /\ st' = [st EXCEPT !.hp = "ens"]
       \/ /\ Ours(st) /\ st.ts = "active" /\ st.clP \in st.dead
          /\ IF Over(st.npg, 2) THEN st' = Park(st)
             ELSE st' = [Unclaim(st) EXCEPT !.hp = "ens", !.npg = @ + 1, !.ev = @ \cup {<<"gone", 0>>}]
       \/ /\ Ours(st) /\ st.ts = "active" /\ st.clP \notin st.dead
          /\ st' = [st EXCEPT !.rd = TRUE, !.hp = "syn"]

\* 4. sync under the claim: a moved session is loaded again in the same P, pinned to A.
Sync ==
    /\ st.hp = "syn"
    /\ \/ /\ ~Alive(st, st.pp)
          /\ \/ /\ ReplaceUnderClaim /\ st.nxt <= NP /\ st.tx[st.clS] /\ st.eng[st.clS] = EngOf[st.pa]
                /\ st' = [st EXCEPT !.dead = @ \cup {st.pp}, !.pp = st.nxt, !.nxt = @ + 1, !.pl = st.clS, !.hp = "p5",
                                    !.ev = @ \cup {<<"replacedunder", 0>>}]
             \/ /\ ~(ReplaceUnderClaim /\ st.nxt <= NP /\ st.tx[st.clS] /\ st.eng[st.clS] = EngOf[st.pa])
                /\ LeftOK(st)
                /\ IF Over(st.npg, 2) THEN st' = Park(st)
                   ELSE st' = [Left(st) EXCEPT !.hp = "ens", !.npg = @ + 1, !.ev = @ \cup {<<"left", 0>>, <<"gone", 0>>}]
       \/ /\ Alive(st, st.pp)
          /\ st' = [st EXCEPT !.hp = "p5"]
       \/ /\ Alive(st, st.pp) /\ st.nmv < MaxMoves
          /\ \/ /\ st.nlf < MaxLoadFail  \* the session cannot be loaded again: P has to be replaced
                /\ LeftOK(st)
                /\ IF Over(st.nsm, 2) THEN st' = Park(st)
                   ELSE st' = [Left(st) EXCEPT !.hp = "ens", !.nmv = @ + 1, !.nlf = @ + 1, !.nsm = @ + 1, !.ev = @ \cup {<<"left", 0>>}]
             \/ /\ Loadable(st, st.clS, st.pp, st.pa)
                /\ IF Over(st.nsm, 2) THEN st' = Park(st)
                   ELSE st' = [st EXCEPT !.hp = "wchk", !.ret = "p5", !.nmv = @ + 1, !.nsm = @ + 1, !.ev = @ \cup {<<"reloaded", 0>>}]

Ok5(s) ==
    CASE Step5 = "full" -> s.cl = "run" /\ s.ts = "active" /\ s.rd /\ s.clS = s.pl /\ s.clP = s.pp /\ s.clA = s.pa
      [] Step5 = "nopid" -> s.cl = "run" /\ s.ts = "active" /\ s.clS = s.pl
      [] OTHER -> TRUE

\* 5. just before the prompt: the host checks the claim answer (running, names S, P's pid and A) and saves the send record
\* "sending" durably (SendRecord.tla). No core call marks the turn: redeemedBefore cancels a redeemed turn the host forgot.
NoHist(s) == NeedsHistory /\ HistCheck = "late" /\ s.lastp /= 0 /\ s.pl /= s.lastp

Prompt ==
    /\ st.hp = "p5"
    /\ \/ /\ ~Alive(st, st.pp)
          /\ IF Over(st.npg, 2) THEN st' = Park(st)
             ELSE st' = [Release(st) EXCEPT !.hp = "ens", !.npg = @ + 1, !.ev = @ \cup {<<"gone", 0>>}]
       \/ \* the host learnt its account is out while it held the claim: an account move under the claim, the claim is given up
          /\ Alive(st, st.pp) /\ st.pa \in st.skip /\ LeftOK(st)
          /\ st' = [Left(st) EXCEPT !.hp = "ens", !.ev = @ \cup {<<"acctmove", 0>>}]
       \/ \* a turn that needs its history is never prompted on a session that does not hold it (the check is after the last load)
          /\ Alive(st, st.pp) /\ st.pa \notin st.skip /\ NoHist(st)
          /\ st' = [Release(st) EXCEPT !.hp = "end", !.endk = "nohistory", !.rec = "none", !.ev = @ \cup {<<"nohistory", 0>>}]
       \/ /\ Alive(st, st.pp) /\ st.pa \notin st.skip /\ ~NoHist(st) /\ ~Ok5(st) /\ LeftOK(st)
          /\ st' = [Left(st) EXCEPT !.hp = "ens", !.ev = @ \cup {<<"gaveup", 0>>}]
       \/ /\ Alive(st, st.pp) /\ st.pa \notin st.skip /\ ~NoHist(st) /\ Ok5(st)
          /\ st' = [st EXCEPT !.rec = "sending", !.hp = "p6", !.ev = @ \cup {<<"marked", 0>>}]

\* 5b. the prompt is written. The engine takes it ("received"), or refuses it empty because the account is out.
PromptSend ==
    /\ st.hp = "p6"
    /\ \/ /\ ~Alive(st, st.pp)   \* gone before the write: nothing was written, the record goes back to starting
          /\ st' = [Release(st) EXCEPT !.rec = "starting", !.hp = "ens", !.ev = @ \cup {<<"diedmarked", 0>>}]
       \/ /\ Alive(st, st.pp)
          /\ LET g == ~(st.cl = "run" /\ st.ts = "active" /\ st.rd /\ st.clS = st.pl /\ st.clP = st.pp /\ st.clA = st.pa)
                 w == st.wr /= "none" \/ st.cl = "term"
                 h == ~Wake /\ st.lastp /= 0 /\ ~st.wd[st.lastp] /\ st.pl /= st.lastp /\ Loadable(st, st.lastp, st.pp, st.pa)
                 v == st.viol \cup (IF NeedsHistory /\ st.lastp /= 0 /\ st.pl /= st.lastp THEN {"nohist"} ELSE {}) \cup (IF ~Wake /\ st.cb /= st.pl THEN {"unbound"} ELSE {}) \cup (IF g THEN {"guard"} ELSE {}) \cup (IF w THEN {"writer"} ELSE {})
                               \cup (IF h THEN {"history"} ELSE {})
             IN \/ /\ st.pa \in st.tOut   \* the engine refuses: the account is out
                   /\ st' = [Release(st) EXCEPT !.rec = "starting", !.viol = v, !.ran = @ \cup {st.pa}, !.skip = @ \cup {st.pa},
                                                !.hp = "ens", !.ev = @ \cup {<<"rejected", st.pa>>}]
                \/ /\ st.pa \notin st.tOut
                   /\ st' = [st EXCEPT !.viol = v, !.took = @ + 1, !.tx[st.pl] = TRUE, !.rec = "received", !.wr = "host", !.hp = "wrote",
                                       !.ev = @ \cup {<<"prompted", 0>>}]

\* the answer is written; the claim ends. A process that dies writing: the core does not requeue a turn whose prompt was taken.
Finish ==
    /\ st.hp = "wrote"
    /\ \/ /\ Alive(st, st.pp)
          /\ st' = [(IF Ours(st) THEN Unclaim(st) ELSE st) EXCEPT !.wr = "none", !.ts = "done", !.rec = "none",
                                                                   !.lastp = IF Wake THEN @ ELSE st.pl, !.hp = "end", !.endk = "prompted"]
       \/ /\ ~Alive(st, st.pp)   \* the engine died writing: a visible failed end, never a second prompt
          /\ st' = [Release(st) EXCEPT !.wr = "none", !.rec = "none", !.hp = "end", !.endk = "failed", !.ts = "done",
                                       !.ev = @ \cup {<<"diedwriting", 0>>}]

\* An engine that outlives the host writes on and ends the turn; the host that crashed shows "resumed".
OrphanFinish ==
    /\ st.hp = "end" /\ st.wr = "host"
    /\ st' = [(IF Ours(st) THEN Unclaim(st) ELSE st) EXCEPT !.wr = "none", !.ts = "done", !.lastp = IF Wake THEN @ ELSE st.pl]

Unpark ==
    /\ st.hp = "park"
    /\ st' = [st EXCEPT !.hp = "ens", !.skip = {}, !.nrf = 0, !.npg = 0, !.nsr = 0, !.nsm = 0, !.rb = 0, !.rpl = 0]

\* ------------------------------------------------------------------ core and world
Reap ==   \* a running claim whose process is gone ends
    /\ st.cl = "run" /\ st.clP \in st.dead /\ st.wr /= "host"
    \* redeemedBefore: a redeemed turn whose host is gone is cancelled, not requeued
    /\ st' = IF st.rd /\ ~Rebegin THEN [Unclaim(st) EXCEPT !.ts = "cancelled"] ELSE Unclaim(st)

TermEnd ==
    /\ st.cl = "term"
    /\ \E x \in Ids \ Used(st), e \in Engs, w \in WS :
         st' = [st EXCEPT !.cl = "none", !.wr = "none", !.wd[x] = w, !.cb = x, !.tx[x] = TRUE, !.eng[x] = e, !.lastp = x]

GoOut == \E a \in Chain \ Safe :
    /\ st.hp /= "end" /\ st.nouts < MaxOuts /\ a \notin st.tOut
    /\ st' = [st EXCEPT !.tOut = @ \cup {a}, !.nouts = @ + 1, !.ev = @ \cup {<<"goout", a>>}]
Recover == \E a \in Chain :
    /\ st.hp /= "end" /\ a \in st.tOut /\ st.nrec < MaxRec
    /\ st' = [st EXCEPT !.tOut = @ \ {a}, !.out = @ \ {a}, !.nrec = @ + 1]
CoreLearn == \E a \in Chain :   \* the core's view: out (its own window data), not told to the host
    /\ st.hp /= "end" /\ a \in st.tOut /\ a \notin st.out
    /\ st' = [st EXCEPT !.out = @ \cup {a}, !.ev = @ \cup {<<"corelearn", a>>}]
HostLearn == \E a \in Chain :   \* the host's own view of a real out, not told to the core
    /\ st.hp /= "end" /\ a \in st.tOut /\ a \notin st.skip
    /\ st' = [st EXCEPT !.skip = @ \cup {a}, !.ev = @ \cup {<<"hostlearn", a>>}]
HostMark == \E a \in Chain :    \* host only (95% usage): the account is not out, the core is not told
    /\ st.hp /= "end" /\ st.nmark < MaxMarks /\ a \notin st.skip /\ a \notin st.hm
    /\ st' = [st EXCEPT !.nmark = @ + 1, !.ev = @ \cup {<<"hostmark", a>>},
                        !.hm = IF SoftMark THEN @ \cup {a} ELSE @, !.skip = IF SoftMark THEN @ ELSE @ \cup {a}]
ProcDie ==
    /\ st.hp /= "end" /\ st.nded < MaxDeaths /\ Alive(st, st.pp)
    /\ st' = [st EXCEPT !.dead = @ \cup {st.pp}, !.nded = @ + 1, !.ev = @ \cup {<<"procdied", 0>>}]
Stop ==    \* a stop or a revoke
    /\ st.hp /= "end" /\ st.nstop < MaxStops /\ st.ts \notin {"done", "cancelled"} /\ st.wr /= "host" /\ st.hp /= "p6"
    /\ st' = [(IF st.cl = "run" THEN [st EXCEPT !.cl = "none", !.rd = FALSE] ELSE st) EXCEPT !.ts = "cancelled", !.nstop = @ + 1]
CoreEnds ==   \* the core ends the claim while the process lives (a lease, a reaper)
    /\ st.hp /= "end" /\ st.nend < MaxEnds /\ st.cl = "run" /\ st.wr /= "host" /\ st.hp /= "p6"
    /\ st' = [Unclaim(st) EXCEPT !.nend = @ + 1]
TermStart ==   \* a terminal claims the conversation between two steps of the start
    /\ st.hp /= "end" /\ st.nterm < MaxTerm /\ st.cl = "none" /\ st.wr = "none" /\ st.ts \notin {"done", "cancelled"}
    /\ st' = [st EXCEPT !.cl = "term", !.wr = "term", !.nterm = @ + 1]
HostCrash ==   \* the host process dies: its item is dropped (or, broken, begun again); an engine writing outlives it
    /\ st.hp /= "end" /\ st.ncr < MaxCrash
    /\ \/ /\ Rebegin
          /\ st' = [st EXCEPT !.dead = IF Alive(st, st.pp) THEN @ \cup {st.pp} ELSE @, !.wr = IF @ = "host" THEN "none" ELSE @,
                              !.hp = "ens", !.skip = {}, !.hm = {}, !.nrf = 0, !.npg = 0, !.nsr = 0, !.nsm = 0, !.rb = 0, !.rpl = 0, !.nrp = 0,
                              !.pp = 0, !.pa = 0, !.pl = 0, !.rec = "starting", !.ncr = @ + 1, !.ev = @ \cup {<<"hostcrash", 0>>}]
       \/ /\ ~Rebegin
          /\ st' = [st EXCEPT !.dead = IF Alive(st, st.pp) /\ st.wr /= "host" THEN @ \cup {st.pp} ELSE @,
                              !.hp = "end", !.rec = "none", !.ncr = @ + 1, !.ev = @ \cup {<<"hostcrash", 0>>},
                              !.endk = CASE st.rec = "starting" -> "notsent" [] st.rec = "sending" -> "maybe" [] OTHER -> "resumed"]
LaneRebind == \E x \in Ids \ Used(st) :   \* another lane of the conversation (or a terminal) binds a session of its own
    /\ st.hp /= "end" /\ st.nlane < MaxLane /\ st.cl = "none" /\ st.wr = "none" /\ st.ts \notin {"done", "cancelled"}
    /\ st' = [st EXCEPT !.cb = x, !.nlane = @ + 1, !.ev = @ \cup {<<"lanerebind", 0>>}]

\* After any load (before the claim, on `have`, under the claim) the session may turn out wider than the agent's permission mode.
\* The host drops it and makes a fresh one in the same process, or in a new one when the engine cannot close it. At most one
\* replacement per turn. The fresh one is bound with `replaces: <the dropped one>`. Under a claim the claim is given up (Left)
\* BEFORE the process is replaced. A session that is still too wide: an owner's turn goes on with it, a guest's ends visibly.
WideCheck ==
    /\ st.hp = "wchk"
    /\ LET s == IF ReplPerLoad THEN [st EXCEPT !.nrp = 0] ELSE st
           held == Ours(s) /\ s.ret = "p5"
           tag == IF s.ret = "enq" THEN "replpre" ELSE IF s.ret = "clm" THEN "replhave" ELSE "replheld"
       IN \/ /\ ~s.wd[s.pl]
             /\ st' = [s EXCEPT !.hp = s.ret]
          \/ /\ s.wd[s.pl] /\ s.nrp >= 1 /\ Owner
             /\ st' = [s EXCEPT !.hp = s.ret, !.ev = @ \cup {<<"stillwide", 0>>}]
          \/ /\ s.wd[s.pl] /\ s.nrp >= 1 /\ ~Owner
             /\ st' = [Release(s) EXCEPT !.hp = "end", !.endk = "refusedwide", !.rec = "none", !.ev = @ \cup {<<"refusedwide", 0>>}]
          \/ \* same process
             /\ s.wd[s.pl] /\ s.nrp = 0 /\ (~held \/ LeftOK(s))
             /\ \E f \in Ids \ Used(s), w \in WS :
                  st' = [(IF held THEN Left(s) ELSE s) EXCEPT !.wd[f] = w, !.mb[f] = s.pp, !.eng[f] = EngOf[s.pa], !.pl = f, !.hs = f,
                              !.rb = 0, !.rpl = IF ReplPerLoad THEN 0 ELSE s.pl, !.nrp = 1, !.repl = @ + 1, !.dr = @ \cup {s.pl},
                              !.viol = IF s.pl \in s.dr THEN @ \cup {"rereplace"} ELSE @,
                              !.hp = IF held THEN "ens" ELSE "wchk", !.ret = IF held THEN "enq" ELSE s.ret,
                              !.ev = @ \cup {<<tag, 0>>}]
          \/ \* a new process (the engine cannot close the session)
             /\ s.wd[s.pl] /\ s.nrp = 0 /\ s.nxt <= NP /\ (~held \/ ReplaceHeld \/ LeftOK(s))
             /\ \E f \in Ids \ Used(s), w \in WS :
                  st' = [(IF held /\ ~ReplaceHeld THEN Left(s) ELSE s) EXCEPT
                              !.dead = IF Alive(s, s.pp) THEN @ \cup {s.pp} ELSE @, !.pp = s.nxt, !.nxt = @ + 1,
                              !.mb[f] = s.nxt, !.mk[s.nxt] = 1, !.eng[f] = EngOf[s.pa], !.wd[f] = w, !.pl = f, !.hs = f,
                              !.rb = 0, !.rpl = IF ReplPerLoad THEN 0 ELSE s.pl, !.nrp = 1, !.repl = @ + 1, !.dr = @ \cup {s.pl},
                              !.viol = IF s.pl \in s.dr THEN @ \cup {"rereplace"} ELSE @,
                              !.hp = "wchk", !.ret = IF held /\ ReplaceHeld THEN "p5" ELSE IF held THEN "enq" ELSE s.ret,
                              !.ev = @ \cup {<<tag, 0>>, <<"replnew", 0>>}]

WakeBegin ==   \* a wake begins between two turns: a turn boundary; its begin binds no session, so it must keep the rebind flag
    /\ st.hp \in {"enq", "clm"} /\ st.nwake < MaxWake /\ st.rpl /= 0
    /\ st' = [st EXCEPT !.nrp = 0, !.repl = 0, !.rpl = IF WakeClears THEN 0 ELSE @, !.nwake = @ + 1, !.ev = @ \cup {<<"wakebegin", 0>>}]

Widen ==   \* the session in use turns out wider than the mode (found at the next load)
    /\ st.hp /= "end" /\ st.nwiden < MaxWiden /\ st.pl /= 0 /\ ~st.wd[st.pl]
    /\ st' = [st EXCEPT !.wd[st.pl] = TRUE, !.nwiden = @ + 1]

HostSteps == WideCheck \/ EnsureProc \/ EnsureSession \/ Enqueue \/ Claim \/ Redeem \/ Sync \/ Prompt \/ PromptSend \/ Finish \/ Unpark
CoreSteps == Reap \/ TermEnd \/ OrphanFinish
World == WakeBegin \/ Widen \/ GoOut \/ Recover \/ CoreLearn \/ HostLearn \/ HostMark \/ ProcDie \/ Stop \/ CoreEnds \/ TermStart \/ HostCrash \/ LaneRebind

Next == HostSteps \/ CoreSteps \/ World

Spec == Init /\ [][Next]_st
        /\ WF_st(WideCheck) /\ WF_st(EnsureProc) /\ WF_st(EnsureSession) /\ WF_st(Enqueue) /\ WF_st(Claim) /\ WF_st(Redeem)
        /\ WF_st(Sync) /\ WF_st(Prompt) /\ WF_st(PromptSend) /\ WF_st(Finish) /\ WF_st(Unpark) /\ WF_st(Reap) /\ WF_st(TermEnd) /\ WF_st(OrphanFinish)

\* ------------------------------------------------------------------ what must hold
TypeOK ==
    /\ st.rb \in 0..NS /\ st.rpl \in 0..NS /\ st.nrp \in 0..1
    /\ st.hp \in {"ens", "ens2", "enq", "clm", "red", "syn", "p5", "p6", "wchk", "wrote", "park", "end"}
    /\ st.cl \in {"none", "run", "term"} /\ st.wr \in {"none", "host", "term"}
    /\ st.ts \in {"none", "queued", "active", "done", "cancelled"} /\ st.tid \in 1..NT
    /\ st.viol \subseteq {"guard", "writer", "history", "second", "wakerow", "unbound", "nohist", "rereplace"}
    /\ st.rec \in {"none", "starting", "sending", "received"}

\* S1. A prompt goes out only under a running claim that names that session, that process and that account.
PromptGuarded == "guard" \notin st.viol
\* S2. At most one prompt per user message, also when a turn id is claimed again after a redeem.
OnePrompt == st.took <= 1
\* S3. One writer per conversation.
OneWriter == "writer" \notin st.viol /\ (st.wr = "host" => (st.cl = "run" \/ st.hp = "wrote"))
\* S4. At most one new session per process.
OneNewSession == "second" \notin st.viol
\* S5. A conversation's prompted session is loaded again whenever it can be (on a backup account too).
HistoryKept == "history" \notin st.viol
\* S6. One notice, only when no account is safe. Never silent: every start ends prompted, stopped, noticed, failed or with a line the
\* person sees ("wasn't sent", "may not have been sent", "resumed").
EndsRight == /\ st.notices <= 1
             /\ st.hp = "end" => (st.endk \in {"prompted", "stopped", "failed", "notsent", "maybe", "resumed", "refusedwide", "nohistory"}
                                 \/ (st.endk = "noticed" /\ Safe = {}))
\* S7. "Wasn't sent" is never a lie, and "resumed" goes only to an agent that took the message.
NotSentTrue == st.endk = "notsent" => st.took = 0
ResumeKnown == st.endk = "resumed" => st.took = 1
\* S9. At most one replacement of a too-wide session per turn, whatever number of loads the turn does.
OneReplace == st.repl <= 1
\* S11. A session that was replaced is never loaded and replaced again, across turns.
NoRereplace == "rereplace" \notin st.viol
\* S12. A turn that needs its history is never prompted on a session without it.
HistoryNeeded == "nohist" \notin st.viol
\* S13. A turn the core queued keeps its id over a Left: it never ends because the id was lost.
NoLostId == st.endk /= "lostid"
\* S10. A prompt goes to the session the conversation is bound to (a wake: its own).
NamedPrompt == "unbound" \notin st.viol
\* S8. A wake writes no session row.
NoWakeRow == "wakerow" \notin st.viol
\* L1. A start ends (prompted, stopped or noticed), whatever the host does in between.
Progress == (st.hp /= "end") ~> (st.hp = "end")

\* ---- reachability (each expected to FAIL: the state it denies can happen)
NeverPrompted == <<"prompted", 0>> \notin st.ev
NeverNoticed == <<"noticed", 0>> \notin st.ev
NeverRefused1 == <<"refused", 1>> \notin st.ev
NeverRefused2 == <<"refused", 2>> \notin st.ev
NeverRejected1 == <<"rejected", 1>> \notin st.ev
NeverRejected2 == <<"rejected", 2>> \notin st.ev
NeverHave == <<"have", 0>> \notin st.ev
NeverRebound == <<"rebound", 0>> \notin st.ev
NeverLeft == <<"left", 0>> \notin st.ev
NeverGaveUp == <<"gaveup", 0>> \notin st.ev
NeverParked == <<"parked", 0>> \notin st.ev
NeverGone == <<"gone", 0>> \notin st.ev
NeverReloaded == <<"reloaded", 0>> \notin st.ev
NeverHostMark1 == <<"hostmark", 1>> \notin st.ev
NeverHostMark2 == <<"hostmark", 2>> \notin st.ev
NeverHostLearn1 == <<"hostlearn", 1>> \notin st.ev
NeverHostLearn2 == <<"hostlearn", 2>> \notin st.ev
NeverCoreLearn1 == <<"corelearn", 1>> \notin st.ev
NeverCoreLearn2 == <<"corelearn", 2>> \notin st.ev
NeverLostReply == <<"lostreply", 0>> \notin st.ev
NeverDiedWriting == <<"diedwriting", 0>> \notin st.ev
NeverMismatch == <<"mismatch", 0>> \notin st.ev
NeverMarked == <<"marked", 0>> \notin st.ev
NeverDiedMarked == <<"diedmarked", 0>> \notin st.ev
NeverOut1 == <<"goout", 1>> \notin st.ev
NeverOut2 == <<"goout", 2>> \notin st.ev
NeverNotSent == st.endk /= "notsent"
NeverMaybe == st.endk /= "maybe"
NeverResumed == st.endk /= "resumed"
NeverLaneRebind == <<"lanerebind", 0>> \notin st.ev
NeverFailed == st.endk /= "failed"
NeverReplPre == <<"replpre", 0>> \notin st.ev
NeverReplHave == <<"replhave", 0>> \notin st.ev
NeverReplHeld == <<"replheld", 0>> \notin st.ev
NeverReplNew == <<"replnew", 0>> \notin st.ev
NeverStillWide == <<"stillwide", 0>> \notin st.ev
NeverRefusedWide == <<"refusedwide", 0>> \notin st.ev
NeverAcctMove == <<"acctmove", 0>> \notin st.ev
NeverNoHistory == st.endk /= "nohistory"
NeverWakeBegin == <<"wakebegin", 0>> \notin st.ev
NeverStopped == <<"stopped", 0>> \notin st.ev
=============================================================================
