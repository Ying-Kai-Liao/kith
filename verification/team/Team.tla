---------------------------- MODULE Team ----------------------------
(* Team agents design (2026-12-08), section 3 T2-T8: one goal, two items,  *)
(* the lead's lane, delivery, the sweep, Kai, a person joining, a restart. *)
(* Switches below select the design (base) or one broken variant.          *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  Items,          \* {"i1","i2"}
  MaxKai,         \* Kai's messages, at most
  MaxRestart,     \* host restarts, at most
  MaxJoin,        \* person joins, at most
  MaxStop,        \* Kai's Stop, at most
  CAS,            \* v1 = FALSE: SweepCommit skips the progress_seq compare
  CommitRecheck,  \* SweepCommit re-checks goal = open (see results.md, finding F1)
  DeliverMode,    \* "atomic" | "markFirst" | "postFirst" (v2) | "checkFirst" (v5)
  Rekick,         \* v3 = FALSE: no SweepRekick
  StopEnds,       \* v4 = FALSE: KaiStop leaves working asks running
  QuietBound,     \* v6 = FALSE: no quiet_n bound, never stuck
  QuietIgnores,   \* v7: "nothing" | "kai" | "notice"
  SeqMax,         \* only for the v6 constraint
  RekickKai,      \* the sweep's level-triggered rekick also covers Kai's unseen line (finding F2)
  StartFails,     \* a lead start can fail (usage out, signed out, a kernel refusal, a lead gone from the room)
  PrItems,        \* the items that may get a tracked PR (one is enough to show the rule)
  PrStalls,       \* v10 = FALSE: no pr-stalled notice, so a goal waiting on a PR is never told anything
  PrStallStuck,   \* v11 = FALSE: a PR that stays stalled never turns the goal stuck (12 h, T6.5)
  PrBlocksQuiet,  \* v9 = FALSE: an open tracked PR does not stop the goal being quiet (T6.3)
  StartBound      \* v8 = FALSE: the sweep rekicks an unseen frontier for ever instead of marking the goal stuck

NoSnap == 99    \* no sweep pass in progress
NotQuiet == 98  \* pass read a not-quiet goal (normalised: seq/quiet_n not kept)

VARIABLES
  goal, seq, quietN,              \* host goal row
  row, ask, alive, delivered,     \* items
  notice, posts,                  \* per item: none|unseen|seen; times posted
  qUnseen, qSince,                \* quiet notices: one unseen?; posted since last bump
  turnRunning, kickPending,       \* lead lane (in memory)
  kaiUnseen, personIn,
  snapSeq, snapQ, snapQuiet,      \* sweep pass snapshot (in memory)
  pend,                           \* split-delivery half done (in memory, v2/v5)
  pr, prUnseen,                   \* P2: tracked PR per item (none|open|stalled|resolved|told), an unseen PR notice
  rekicks,                        \* rekicks of this unseen frontier (in memory); 3 = stuck: the lead didn't start
  kaiN, restartN, joinN, stopN

vars == <<pr, prUnseen, goal, seq, quietN, row, ask, alive, delivered, notice, posts,
          qUnseen, qSince, turnRunning, kickPending, kaiUnseen, personIn,
          snapSeq, snapQ, snapQuiet, pend, rekicks, kaiN, restartN, joinN, stopN>>

Settled(i) == ask[i] \in {"answered", "lost"}
PrInFlight(i) == pr[i] \in {"open", "stalled"}   \* a tracked PR nobody has resolved (T6.3)
UnseenNotice == (\E i \in Items : notice[i] = "unseen") \/ qUnseen \/ prUnseen

TypeOK ==
  /\ goal \in {"open", "stuck", "done", "dropped", "paused"}
  /\ seq \in Nat /\ quietN \in Nat
  /\ row \in [Items -> BOOLEAN]
  /\ ask \in [Items -> {"none", "working", "answered", "lost", "ended"}]
  /\ alive \in [Items -> BOOLEAN] /\ delivered \in [Items -> BOOLEAN]
  /\ notice \in [Items -> {"none", "unseen", "seen"}] /\ posts \in [Items -> Nat]
  /\ qUnseen \in BOOLEAN /\ qSince \in Nat
  /\ turnRunning \in BOOLEAN /\ kickPending \in BOOLEAN
  /\ kaiUnseen \in BOOLEAN /\ personIn \in BOOLEAN
  /\ pend \in [Items -> BOOLEAN] /\ rekicks \in 0..3
  /\ pr \in [Items -> {"none", "open", "stalled", "resolved", "told"}] /\ prUnseen \in BOOLEAN

Init ==
  /\ goal = "open" /\ seq = 0 /\ quietN = 0
  /\ row = [i \in Items |-> FALSE] /\ ask = [i \in Items |-> "none"]
  /\ alive = [i \in Items |-> FALSE] /\ delivered = [i \in Items |-> FALSE]
  /\ notice = [i \in Items |-> "none"] /\ posts = [i \in Items |-> 0]
  /\ qUnseen = FALSE /\ qSince = 0
  /\ turnRunning = TRUE          \* the turn that opened the goal
  /\ kickPending = FALSE /\ kaiUnseen = FALSE /\ personIn = FALSE
  /\ snapSeq = NoSnap /\ snapQ = 0 /\ snapQuiet = FALSE
  /\ pend = [i \in Items |-> FALSE] /\ rekicks = 0
  /\ pr = [i \in Items |-> "none"] /\ prUnseen = FALSE
  /\ kaiN = 0 /\ restartN = 0 /\ joinN = 0 /\ stopN = 0

-----------------------------------------------------------------------------
(* Lead lane *)
LeadTurnStart ==
  /\ ~turnRunning
  /\ kickPending      \* the actor runs only when kicked (in memory)
  /\ rekicks' = IF rekicks = 3 THEN 3 ELSE 0   \* a start sees the frontier; the stuck mark stays until Kai writes
  /\ goal # "paused" /\ ~personIn
  /\ turnRunning' = TRUE /\ kickPending' = FALSE
  /\ notice' = [i \in Items |-> IF notice[i] = "unseen" THEN "seen" ELSE notice[i]]
  /\ qUnseen' = FALSE /\ kaiUnseen' = FALSE /\ prUnseen' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, posts, qSince,
                 personIn, snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN, pr>>

LeadHand(i) ==
  /\ turnRunning /\ goal = "open" /\ ~personIn /\ ~row[i]
  /\ row' = [row EXCEPT ![i] = TRUE] /\ ask' = [ask EXCEPT ![i] = "working"]
  /\ alive' = [alive EXCEPT ![i] = TRUE]
  /\ rekicks' = 0
  /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ UNCHANGED <<goal, delivered, notice, posts, qUnseen, turnRunning, kickPending,
                 kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN, pr, prUnseen>>

LeadDone ==
  /\ turnRunning /\ goal = "open" /\ \A i \in Items : ask[i] # "working"
  /\ \A i \in Items : ~PrInFlight(i)   \* T3: done waits for a tracked PR
  /\ goal' = "done"
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

LeadTurnEnd ==
  /\ turnRunning /\ turnRunning' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

-----------------------------------------------------------------------------
(* Members *)
MemberSettle(i) ==
  /\ ask[i] = "working" /\ alive[i]
  /\ ask' = [ask EXCEPT ![i] = "answered"] /\ alive' = [alive EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

MemberDie(i) ==
  /\ ask[i] = "working" /\ alive[i]
  /\ alive' = [alive EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

-----------------------------------------------------------------------------
(* Delivery (T5) *)
CanDeliver(i) ==
  Settled(i) /\ ~delivered[i] /\ goal \in {"open", "stuck"} /\ ~personIn

\* posting the notice: durable notice, progress, stuck -> open, kick
PostNotice(i) ==
  /\ notice' = [notice EXCEPT ![i] = "unseen"] /\ posts' = [posts EXCEPT ![i] = @ + 1]
  /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ goal' = IF goal = "stuck" /\ rekicks # 3 THEN "open" ELSE goal
  /\ rekicks' = IF rekicks = 3 THEN 3 ELSE 0
  /\ kickPending' = TRUE

DeliverAtomic(i) ==
  /\ DeliverMode = "atomic" /\ CanDeliver(i)
  /\ PostNotice(i) /\ delivered' = [delivered EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<row, ask, alive, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN, pr, prUnseen>>

\* v2a: mark delivered, then (later) post
MarkFirstA(i) ==
  /\ DeliverMode = "markFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ delivered' = [delivered EXCEPT ![i] = TRUE] /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>
MarkFirstB(i) ==
  /\ DeliverMode = "markFirst" /\ pend[i] /\ goal \in {"open", "stuck"} /\ ~personIn
  /\ PostNotice(i) /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<row, ask, alive, delivered, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN, pr, prUnseen>>

\* v2b: post, then (later) mark delivered
PostFirstA(i) ==
  /\ DeliverMode = "postFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ PostNotice(i) /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<row, ask, alive, delivered, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN, pr, prUnseen>>
PostFirstB(i) ==
  /\ DeliverMode = "postFirst" /\ pend[i]
  /\ delivered' = [delivered EXCEPT ![i] = TRUE] /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

\* v5: check the room in one action, post in a later one without re-checking
CheckFirstA(i) ==
  /\ DeliverMode = "checkFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>
CheckFirstB(i) ==
  /\ DeliverMode = "checkFirst" /\ pend[i]
  /\ PostNotice(i) /\ delivered' = [delivered EXCEPT ![i] = TRUE]
  /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<row, ask, alive, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN, pr, prUnseen>>

Deliver(i) ==
  \/ DeliverAtomic(i) \/ MarkFirstA(i) \/ MarkFirstB(i)
  \/ PostFirstA(i) \/ PostFirstB(i) \/ CheckFirstA(i) \/ CheckFirstB(i)

-----------------------------------------------------------------------------
(* Sweep (T6) *)
SweepLost(i) ==
  /\ ask[i] = "working" /\ ~alive[i]
  /\ ask' = [ask EXCEPT ![i] = "lost"]
  /\ UNCHANGED <<goal, seq, quietN, row, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

SweepRekick ==
  /\ Rekick /\ (UnseenNotice \/ (RekickKai /\ kaiUnseen)) /\ ~turnRunning /\ ~kickPending
  /\ (~StartBound \/ rekicks < 2)
  /\ kickPending' = TRUE
  /\ rekicks' = IF StartBound THEN rekicks + 1 ELSE rekicks
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, pr, prUnseen>>

\* A lead start that fails (StartFails): the kick is spent and nothing is seen. The host writes an error notice, not a result.
LeadStartFails ==
  /\ StartFails /\ ~turnRunning /\ kickPending
  /\ kickPending' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, rekicks,
                 kaiN, restartN, joinN, stopN, pr, prUnseen>>

\* After two rekicks of one unseen frontier with nothing seen and no progress, the goal is stuck once ("the lead didn't start").
SweepNoStart ==
  /\ StartBound /\ goal = "open" /\ rekicks >= 2
  /\ (UnseenNotice \/ (RekickKai /\ kaiUnseen)) /\ ~turnRunning /\ ~kickPending
  /\ goal' = "stuck" /\ rekicks' = 3
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, pr, prUnseen>>

QuietNow ==
  /\ goal = "open"
  /\ \A i \in Items : ask[i] # "working"
  /\ \A i \in Items : Settled(i) => delivered[i]
  /\ (~PrBlocksQuiet \/ \A i \in Items : ~PrInFlight(i))
  /\ QuietIgnores = "notice" \/ ~UnseenNotice
  /\ ~turnRunning /\ ~kickPending
  /\ QuietIgnores = "kai" \/ ~kaiUnseen

SweepRead ==
  /\ snapSeq = NoSnap
  /\ IF QuietNow THEN snapSeq' = seq /\ snapQ' = quietN /\ snapQuiet' = TRUE
                ELSE snapSeq' = NotQuiet /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, pend,
                 kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

\* The pass writes the quiet_n it computed from its snapshot (with CAS that equals the row's).
CommitOK == (~CAS \/ snapSeq = seq) /\ snapQuiet /\ (~CommitRecheck \/ goal = "open")

SweepCommit ==
  /\ snapSeq # NoSnap
  /\ snapSeq' = NoSnap
  /\ IF CommitOK /\ (snapQ < 2 \/ ~QuietBound)
     THEN /\ qUnseen' = TRUE /\ quietN' = snapQ + 1 /\ qSince' = qSince + 1
          /\ kickPending' = TRUE
          /\ UNCHANGED goal
     ELSE IF CommitOK
     THEN /\ goal' = "stuck"
          /\ UNCHANGED <<qUnseen, quietN, qSince, kickPending, rekicks, pr, prUnseen>>
     ELSE UNCHANGED <<goal, qUnseen, quietN, qSince, kickPending, rekicks, pr, prUnseen>>
  /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ UNCHANGED <<seq, row, ask, alive, delivered, notice, posts, turnRunning, kaiUnseen,
                 personIn, pend, kaiN, restartN, joinN, stopN, rekicks, pr, prUnseen>>

-----------------------------------------------------------------------------
(* PR items (P2: T3 track, T4, T6.2). The lead tracks a PR of an item; GitHub resolves it (merged or closed) whenever it likes; *)
(* the sweep delivers the resolution, and tells the lead of an open PR that has not moved for 6 h. Delivery is the same one      *)
(* transaction as any result (notice, mark and the item's PR columns), so it is one atomic step here as DeliverAtomic is.      *)
PrCanDeliver == goal \in {"open", "stuck"} /\ ~personIn

\* a PR notice is a team notice: durable, progress, stuck -> open, kick
PrNotice ==
  /\ prUnseen' = TRUE /\ kickPending' = TRUE
  /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ goal' = IF goal = "stuck" /\ rekicks # 3 THEN "open" ELSE goal
  /\ rekicks' = IF rekicks = 3 THEN 3 ELSE 0

LeadTrack(i) ==
  /\ i \in PrItems /\ turnRunning /\ goal = "open" /\ ~personIn /\ row[i] /\ pr[i] = "none"
  /\ pr' = [pr EXCEPT ![i] = "open"]
  /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0 /\ rekicks' = 0
  /\ UNCHANGED <<goal, row, ask, alive, delivered, notice, posts, qUnseen, turnRunning, kickPending, kaiUnseen,
                 personIn, snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN, prUnseen>>

\* GitHub: the PR is merged or closed (no fairness: it may never be)
PrResolve(i) ==
  /\ PrInFlight(i) /\ pr' = [pr EXCEPT ![i] = "resolved"]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince, turnRunning,
                 kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, rekicks,
                 kaiN, restartN, joinN, stopN, prUnseen>>

\* T6.2: pr-merged / pr-closed, once
PrDeliver(i) ==
  /\ pr[i] = "resolved" /\ PrCanDeliver /\ PrNotice
  /\ pr' = [pr EXCEPT ![i] = "told"]
  /\ UNCHANGED <<row, ask, alive, delivered, notice, posts, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN>>

\* T6.2: pr-stalled, once per PR (one head): an open PR with no change for 6 h (pr-red is the same step for the model: a PR notice)
PrStalled(i) ==
  /\ PrStalls /\ pr[i] = "open" /\ PrCanDeliver /\ PrNotice
  /\ pr' = [pr EXCEPT ![i] = "stalled"]
  /\ UNCHANGED <<row, ask, alive, delivered, notice, posts, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN>>

\* T6.5: a PR still unchanged 12 h after its stall was told turns the goal stuck, in the situation where the quiet test would hold
\* but for the PR (the sweep's commit is one step here: it holds the goal lock, and its compare-and-set covers a line of Kai's)
PrStallStuckStep(i) ==
  /\ PrStallStuck /\ pr[i] = "stalled" /\ goal = "open" /\ ~personIn
  /\ \A j \in Items : ask[j] # "working"
  /\ \A j \in Items : Settled(j) => delivered[j]
  /\ ~UnseenNotice /\ ~turnRunning /\ ~kickPending /\ ~kaiUnseen
  /\ goal' = "stuck"
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince, turnRunning, kickPending,
                 kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, rekicks, kaiN, restartN, joinN, stopN, pr, prUnseen>>

-----------------------------------------------------------------------------
(* Environment: Kai, a person, a restart *)
KaiMessage ==
  /\ kaiN < MaxKai /\ kaiN' = kaiN + 1
  /\ rekicks' = 0
  /\ kaiUnseen' = TRUE /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ kickPending' = TRUE   \* the message is queued on the lane (in memory)
  /\ goal' = IF goal = "stuck" THEN "open" ELSE goal
  /\ UNCHANGED <<row, ask, alive, delivered, notice, posts, qUnseen, turnRunning,
                 personIn, snapSeq, snapQ, snapQuiet, pend, restartN, joinN, stopN, pr, prUnseen>>

KaiStop ==
  /\ stopN < MaxStop /\ goal \notin {"done", "dropped"} /\ stopN' = stopN + 1
  /\ goal' = "dropped"
  /\ IF StopEnds
     THEN /\ ask' = [i \in Items |-> IF ask[i] = "working" THEN "ended" ELSE ask[i]]
          /\ alive' = [i \in Items |-> IF ask[i] = "working" THEN FALSE ELSE alive[i]]
     ELSE UNCHANGED <<ask, alive, rekicks, pr, prUnseen>>
  /\ UNCHANGED <<seq, quietN, row, delivered, notice, posts, qUnseen, qSince, turnRunning,
                 kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, rekicks, pr, prUnseen>>

PersonJoin ==
  /\ joinN < MaxJoin /\ ~personIn /\ joinN' = joinN + 1
  /\ personIn' = TRUE
  /\ goal' = IF goal \in {"open", "stuck"} THEN "paused" ELSE goal
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, stopN, rekicks, pr, prUnseen>>

PersonLeave ==
  /\ personIn /\ personIn' = FALSE
  /\ goal' = IF goal = "paused" THEN (IF rekicks = 3 THEN "stuck" ELSE "open") ELSE goal
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, snapSeq, snapQ, snapQuiet, pend, rekicks,
                 kaiN, restartN, joinN, stopN, pr, prUnseen>>

HostRestart ==
  /\ restartN < MaxRestart /\ restartN' = restartN + 1
  /\ turnRunning' = FALSE /\ kickPending' = FALSE /\ snapSeq' = NoSnap /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ rekicks' = IF rekicks = 3 THEN 3 ELSE 0   \* the count is in memory; the stuck mark (stuck_reason) is stored
  /\ pend' = [i \in Items |-> FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 kaiUnseen, personIn, kaiN, joinN, stopN, pr, prUnseen>>

-----------------------------------------------------------------------------
Next ==
  \/ LeadTurnStart \/ LeadDone \/ LeadTurnEnd
  \/ \E i \in Items : LeadHand(i) \/ MemberSettle(i) \/ MemberDie(i) \/ Deliver(i) \/ SweepLost(i)
  \/ \E i \in Items : LeadTrack(i) \/ PrResolve(i) \/ PrDeliver(i) \/ PrStalled(i) \/ PrStallStuckStep(i)
  \/ SweepRekick \/ SweepRead \/ SweepCommit \/ LeadStartFails \/ SweepNoStart
  \/ KaiMessage \/ KaiStop \/ PersonJoin \/ PersonLeave \/ HostRestart

\* Weak fairness on host/system actions only; a person who joins is assumed to leave.
Fairness ==
  /\ WF_vars(LeadTurnStart) /\ WF_vars(LeadTurnEnd)
  /\ \A i \in Items : WF_vars(MemberSettle(i)) /\ WF_vars(SweepLost(i))
  /\ \A i \in Items : WF_vars(DeliverAtomic(i)) /\ WF_vars(MarkFirstA(i)) /\ WF_vars(MarkFirstB(i))
                       /\ WF_vars(PostFirstA(i)) /\ WF_vars(PostFirstB(i))
                       /\ WF_vars(CheckFirstA(i)) /\ WF_vars(CheckFirstB(i))
  /\ WF_vars(SweepRekick) /\ WF_vars(SweepRead) /\ WF_vars(SweepCommit) /\ WF_vars(SweepNoStart)
  /\ \A i \in Items : WF_vars(PrDeliver(i)) /\ WF_vars(PrStalled(i)) /\ WF_vars(PrStallStuckStep(i))
  /\ WF_vars(PersonLeave)

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
(* Properties *)

\* 1. NoLostResult (T5, T6.1)
DeliverOnce == \A i \in Items : posts[i] <= 1
NoLostResult ==
  \A i \in Items : Settled(i) ~> (notice[i] = "seen" \/ goal \in {"done", "dropped"})

\* 2. NoSilentStall (T6.3-5): the goal ends up done, dropped, stuck (Kai told) or paused.
NoSilentStall == <>[](goal \in {"done", "dropped", "stuck", "paused"})

\* 2b. NoSilentPr (T6.2): an open goal on an open tracked PR is told of the stall (or the PR resolves, or the goal ends).
NoSilentPr ==
  (goal = "open" /\ (\E i \in Items : pr[i] = "open"))
    ~> (goal # "open" \/ (\A i \in Items : pr[i] # "open"))

\* 2c. NoLostPr (T6.2): a resolved PR reaches the lead, unless the goal ended first.
NoLostPr == \A i \in Items : (pr[i] = "resolved") ~> (pr[i] = "told" \/ goal \in {"done", "dropped"})

\* 2d. NeverStuckWhilePr: a goal turns stuck over an open tracked PR only after the PR's stall was told (T6.2, T6.5).
NeverStuckWhilePr == goal = "stuck" /\ rekicks # 3 => \A i \in Items : pr[i] # "open"

\* 3. BoundedWakes (G1)
BoundedWakes == quietN <= 2 /\ qSince <= 2

\* 4. NeverStuckWhileWorking (T6.4 CAS)
NeverStuckWhileWorking ==
  goal = "stuck" /\ rekicks # 3 =>
    \A i \in Items : ~(ask[i] = "working" /\ alive[i]) /\ ~(Settled(i) /\ ~delivered[i])

\* 5. OneWriter (T5): the actor queue's single running turn; holds by construction
\*    (turnRunning is one flag), kept so a change to LeadTurnStart is caught.
OneWriter == turnRunning \in BOOLEAN

\* 6. NoItemAfterClose (T2)
ClosedNoWork ==
  /\ goal = "dropped" => \A i \in Items : ask[i] # "working"
  /\ goal = "done" => \A i \in Items : ask[i] # "working"
NoItemAfterClose ==
  [][(goal \in {"done", "dropped"}) => (\A i \in Items : ~(ask[i] # "working" /\ ask'[i] = "working"))]_vars

\* Goal state machine (T2): done/dropped final; stuck only from open (sweep).
GoalTransitions ==
  [][ /\ (goal \in {"done", "dropped"} => goal' = goal)
      /\ (goal' = "stuck" /\ goal # "stuck" => goal = "open" \/ (goal = "paused" /\ rekicks = 3)) ]_vars

\* 7. NothingWhilePerson (T8)
NothingWhilePerson ==
  [][personIn => /\ posts' = posts /\ ~(qSince' > qSince) /\ row' = row
                 /\ ~(~turnRunning /\ turnRunning')]_vars

\* extra (v7 probe): a goal goes stuck only after the lead has seen every result notice
StuckAllSeen == goal = "stuck" => ~UnseenNotice

SeqConstraint == seq <= SeqMax /\ qSince <= SeqMax /\ quietN <= SeqMax
=============================================================================
