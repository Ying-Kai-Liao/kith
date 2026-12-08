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
  rekicks,                        \* rekicks of this unseen frontier (in memory); 3 = stuck: the lead didn't start
  kaiN, restartN, joinN, stopN

vars == <<goal, seq, quietN, row, ask, alive, delivered, notice, posts,
          qUnseen, qSince, turnRunning, kickPending, kaiUnseen, personIn,
          snapSeq, snapQ, snapQuiet, pend, rekicks, kaiN, restartN, joinN, stopN>>

Settled(i) == ask[i] \in {"answered", "lost"}
UnseenNotice == (\E i \in Items : notice[i] = "unseen") \/ qUnseen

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
  /\ qUnseen' = FALSE /\ kaiUnseen' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, posts, qSince,
                 personIn, snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN>>

LeadHand(i) ==
  /\ turnRunning /\ goal = "open" /\ ~personIn /\ ~row[i]
  /\ row' = [row EXCEPT ![i] = TRUE] /\ ask' = [ask EXCEPT ![i] = "working"]
  /\ alive' = [alive EXCEPT ![i] = TRUE]
  /\ rekicks' = 0
  /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ UNCHANGED <<goal, delivered, notice, posts, qUnseen, turnRunning, kickPending,
                 kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN>>

LeadDone ==
  /\ turnRunning /\ goal = "open" /\ \A i \in Items : ask[i] # "working"
  /\ goal' = "done"
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks>>

LeadTurnEnd ==
  /\ turnRunning /\ turnRunning' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks>>

-----------------------------------------------------------------------------
(* Members *)
MemberSettle(i) ==
  /\ ask[i] = "working" /\ alive[i]
  /\ ask' = [ask EXCEPT ![i] = "answered"] /\ alive' = [alive EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks>>

MemberDie(i) ==
  /\ ask[i] = "working" /\ alive[i]
  /\ alive' = [alive EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN, rekicks>>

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
                 snapSeq, snapQ, snapQuiet, pend, kaiN, restartN, joinN, stopN>>

\* v2a: mark delivered, then (later) post
MarkFirstA(i) ==
  /\ DeliverMode = "markFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ delivered' = [delivered EXCEPT ![i] = TRUE] /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks>>
MarkFirstB(i) ==
  /\ DeliverMode = "markFirst" /\ pend[i] /\ goal \in {"open", "stuck"} /\ ~personIn
  /\ PostNotice(i) /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<row, ask, alive, delivered, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN>>

\* v2b: post, then (later) mark delivered
PostFirstA(i) ==
  /\ DeliverMode = "postFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ PostNotice(i) /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<row, ask, alive, delivered, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN>>
PostFirstB(i) ==
  /\ DeliverMode = "postFirst" /\ pend[i]
  /\ delivered' = [delivered EXCEPT ![i] = TRUE] /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks>>

\* v5: check the room in one action, post in a later one without re-checking
CheckFirstA(i) ==
  /\ DeliverMode = "checkFirst" /\ CanDeliver(i) /\ ~pend[i]
  /\ pend' = [pend EXCEPT ![i] = TRUE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet,
                 kaiN, restartN, joinN, stopN, rekicks>>
CheckFirstB(i) ==
  /\ DeliverMode = "checkFirst" /\ pend[i]
  /\ PostNotice(i) /\ delivered' = [delivered EXCEPT ![i] = TRUE]
  /\ pend' = [pend EXCEPT ![i] = FALSE]
  /\ UNCHANGED <<row, ask, alive, qUnseen, turnRunning, kaiUnseen, personIn,
                 snapSeq, snapQ, snapQuiet, kaiN, restartN, joinN, stopN>>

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
                 kaiN, restartN, joinN, stopN, rekicks>>

SweepRekick ==
  /\ Rekick /\ (UnseenNotice \/ (RekickKai /\ kaiUnseen)) /\ ~turnRunning /\ ~kickPending
  /\ (~StartBound \/ rekicks < 2)
  /\ kickPending' = TRUE
  /\ rekicks' = IF StartBound THEN rekicks + 1 ELSE rekicks
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN>>

\* A lead start that fails (StartFails): the kick is spent and nothing is seen. The host writes an error notice, not a result.
LeadStartFails ==
  /\ StartFails /\ ~turnRunning /\ kickPending
  /\ kickPending' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend, rekicks,
                 kaiN, restartN, joinN, stopN>>

\* After two rekicks of one unseen frontier with nothing seen and no progress, the goal is stuck once ("the lead didn't start").
SweepNoStart ==
  /\ StartBound /\ goal = "open" /\ rekicks >= 2
  /\ (UnseenNotice \/ (RekickKai /\ kaiUnseen)) /\ ~turnRunning /\ ~kickPending
  /\ goal' = "stuck" /\ rekicks' = 3
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, stopN>>

QuietNow ==
  /\ goal = "open"
  /\ \A i \in Items : ask[i] # "working"
  /\ \A i \in Items : Settled(i) => delivered[i]
  /\ QuietIgnores = "notice" \/ ~UnseenNotice
  /\ ~turnRunning /\ ~kickPending
  /\ QuietIgnores = "kai" \/ ~kaiUnseen

SweepRead ==
  /\ snapSeq = NoSnap
  /\ IF QuietNow THEN snapSeq' = seq /\ snapQ' = quietN /\ snapQuiet' = TRUE
                ELSE snapSeq' = NotQuiet /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, personIn, pend,
                 kaiN, restartN, joinN, stopN, rekicks>>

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
          /\ UNCHANGED <<qUnseen, quietN, qSince, kickPending, rekicks>>
     ELSE UNCHANGED <<goal, qUnseen, quietN, qSince, kickPending, rekicks>>
  /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ UNCHANGED <<seq, row, ask, alive, delivered, notice, posts, turnRunning, kaiUnseen,
                 personIn, pend, kaiN, restartN, joinN, stopN, rekicks>>

-----------------------------------------------------------------------------
(* Environment: Kai, a person, a restart *)
KaiMessage ==
  /\ kaiN < MaxKai /\ kaiN' = kaiN + 1
  /\ rekicks' = 0
  /\ kaiUnseen' = TRUE /\ seq' = seq + 1 /\ quietN' = 0 /\ qSince' = 0
  /\ kickPending' = TRUE   \* the message is queued on the lane (in memory)
  /\ goal' = IF goal = "stuck" THEN "open" ELSE goal
  /\ UNCHANGED <<row, ask, alive, delivered, notice, posts, qUnseen, turnRunning,
                 personIn, snapSeq, snapQ, snapQuiet, pend, restartN, joinN, stopN>>

KaiStop ==
  /\ stopN < MaxStop /\ goal \notin {"done", "dropped"} /\ stopN' = stopN + 1
  /\ goal' = "dropped"
  /\ IF StopEnds
     THEN /\ ask' = [i \in Items |-> IF ask[i] = "working" THEN "ended" ELSE ask[i]]
          /\ alive' = [i \in Items |-> IF ask[i] = "working" THEN FALSE ELSE alive[i]]
     ELSE UNCHANGED <<ask, alive, rekicks>>
  /\ UNCHANGED <<seq, quietN, row, delivered, notice, posts, qUnseen, qSince, turnRunning,
                 kickPending, kaiUnseen, personIn, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, joinN, rekicks>>

PersonJoin ==
  /\ joinN < MaxJoin /\ ~personIn /\ joinN' = joinN + 1
  /\ personIn' = TRUE
  /\ goal' = IF goal \in {"open", "stuck"} THEN "paused" ELSE goal
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, snapSeq, snapQ, snapQuiet, pend,
                 kaiN, restartN, stopN, rekicks>>

PersonLeave ==
  /\ personIn /\ personIn' = FALSE
  /\ goal' = IF goal = "paused" THEN (IF rekicks = 3 THEN "stuck" ELSE "open") ELSE goal
  /\ UNCHANGED <<seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 turnRunning, kickPending, kaiUnseen, snapSeq, snapQ, snapQuiet, pend, rekicks,
                 kaiN, restartN, joinN, stopN>>

HostRestart ==
  /\ restartN < MaxRestart /\ restartN' = restartN + 1
  /\ turnRunning' = FALSE /\ kickPending' = FALSE /\ snapSeq' = NoSnap /\ snapQ' = 0 /\ snapQuiet' = FALSE
  /\ rekicks' = IF rekicks = 3 THEN 3 ELSE 0   \* the count is in memory; the stuck mark (stuck_reason) is stored
  /\ pend' = [i \in Items |-> FALSE]
  /\ UNCHANGED <<goal, seq, quietN, row, ask, alive, delivered, notice, posts, qUnseen, qSince,
                 kaiUnseen, personIn, kaiN, joinN, stopN>>

-----------------------------------------------------------------------------
Next ==
  \/ LeadTurnStart \/ LeadDone \/ LeadTurnEnd
  \/ \E i \in Items : LeadHand(i) \/ MemberSettle(i) \/ MemberDie(i) \/ Deliver(i) \/ SweepLost(i)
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
