------------------------------ MODULE FollowUps ------------------------------
(***************************************************************************)
(* Agent follow-ups (designs/2026-12-08-follow-ups; serve/host/src/followups). *)
(* A follow-up is a host row (serve.db `follow_ups`) plus an ordinary one-time *)
(* job in the agent's jobs.json, which the agent's own runs can edit. The row  *)
(* alone grants and limits. This models ONE follow-up:                        *)
(*   - who may create it, and what makes it "owner-requested" (only signals    *)
(*     the host sees);                                                         *)
(*   - an edit of the job voiding the row's powers (lesson #1038);             *)
(*   - cancel and sweep ending a row: the job is dropped first, then the row,  *)
(*     so a crash between leaves a live row with no job (which the sweep ends),*)
(*     never a live job under an ended row;                                    *)
(*   - the launch check before an engine starts;                               *)
(*   - a create that stops between its row and its job write is settled by     *)
(*     the sweep.                                                              *)
(* A crash is a step not taken: an action never runs again unless it is fair. *)
(* Switches turn one guard off at a time (verification/follow-ups/checks.tsv). *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS AnyCaller,    \* TRUE: a guest, bot or room token may create too (the host refuses them)
          TrustClaim,   \* TRUE: the agent's own "the owner asked" flag raises the row
          DropFirst,    \* TRUE: cancel and sweep drop the job, then end the row; FALSE: the other order
          LaunchChecks, \* TRUE: the launch asks the row before an engine starts
          MatchPowers,  \* TRUE: powers hold only while the job is as the row set it
          Settle,       \* TRUE: the sweep settles a row left `setting`
          EndedSweep,   \* TRUE: the sweep drops the job an ended row left behind
          MaxEdits

Callers == {"owner", "guest", "bot", "room"}
\* What the host can see of the run: an owner's app message, a tty, an owner's routine; or nothing.
Signals == {"app", "term", "routine", "none"}
HostSignals == {"app", "term", "routine"}

VARIABLES state,      \* "none" | "setting" | "set" | "ended"
          creator, signal, ownerReq,
          rT, rK,     \* the trigger and task the row set (versions)
          jx, jT, jK, \* the job exists; its trigger and task
          edits, gone, cancelAsked, cancelPc, endedBy,
          eng, engState, engMatch

vars == <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

Match == jx /\ jT = rT /\ jK = rK

Init == /\ state = "none" /\ creator = "none" /\ signal = "none" /\ ownerReq = FALSE
        /\ rT = 0 /\ rK = 0 /\ jx = FALSE /\ jT = 0 /\ jK = 0 /\ edits = 0
        /\ gone = FALSE /\ cancelAsked = FALSE /\ cancelPc = "idle" /\ endedBy = "none"
        /\ eng = "none" /\ engState = "none" /\ engMatch = FALSE

Create(c, s, claim) ==
  /\ state = "none"
  /\ (AnyCaller \/ c = "owner")
  /\ state' = "setting" /\ creator' = c /\ signal' = s
  /\ ownerReq' = IF TrustClaim THEN (s \in HostSignals \/ claim) ELSE s \in HostSignals
  /\ UNCHANGED <<rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

Put == /\ state = "setting" /\ ~jx
       /\ jx' = TRUE /\ jT' = rT /\ jK' = rK
       /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

MarkSet == /\ state = "setting" /\ Match
           /\ state' = "set"
           /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

\* The agent edits the job's trigger or task in its own jobs.json.
AgentEdit == /\ jx /\ edits < MaxEdits
             /\ edits' = edits + 1
             /\ \/ jT' = jT + 1 /\ jK' = jK
                \/ jK' = jK + 1 /\ jT' = jT
             /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

\* The environment: Kai cancels in Routines, or the reason is gone (source deleted, card answered, expires_at).
OwnerAsksCancel == /\ ~cancelAsked /\ cancelAsked' = TRUE
                   /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelPc, endedBy, eng, engState, engMatch>>
ReasonGone == /\ ~gone /\ gone' = TRUE
              /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

Wants == cancelAsked \/ gone

\* Cancel or sweep of a set row whose job is still its own: two steps, in the order DropFirst says.
DropJob == /\ Wants /\ cancelPc = "idle"
           /\ IF DropFirst THEN state = "set" ELSE (state = "ended" /\ endedBy = "cancel")
           /\ jx' = IF Match THEN FALSE ELSE jx
           /\ cancelPc' = "dropped"
           /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jT, jK, edits, gone, cancelAsked, endedBy, eng, engState, engMatch>>
EndRow == /\ state = "set" /\ Wants
          /\ IF DropFirst THEN cancelPc = "dropped" ELSE cancelPc = "idle"
          /\ state' = "ended" /\ endedBy' = "cancel"
          /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>>

\* A set row whose job is gone or edited ends (an edited job is a plain job now: it is not dropped).
SweepNoJob == /\ state = "set" /\ ~Match
              /\ state' = "ended" /\ endedBy' = "cancel"
              /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>>

\* A row left `setting` (a crash between its row and its mark): the job is there as written, or it never was.
SettleStale == /\ Settle /\ state = "setting"
               /\ IF Match THEN state' = "set" ELSE state' = "ended"
               /\ endedBy' = IF Match THEN endedBy ELSE "cancel"
               /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>>

\* The sweep drops the job an ended row left behind (a launch ended the row).
SweepEndedJob == /\ EndedSweep /\ state = "ended" /\ Match
                 /\ jx' = FALSE
                 /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>

Valid == state = "set" /\ Match /\ ~gone

\* The core fires the job: the launch asks the row first.
Fire == /\ jx /\ eng = "none"
        /\ IF LaunchChecks THEN Valid ELSE TRUE
        /\ eng' = IF ownerReq /\ state = "set" /\ (~MatchPowers \/ Match) THEN "powers" ELSE "plain"
        /\ engState' = state /\ engMatch' = Match
        /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy>>
\* A row no longer valid ends at the launch (the job is the sweep's to drop).
LaunchRefuse == /\ LaunchChecks /\ jx /\ eng = "none" /\ state = "set" /\ ~Valid
                /\ state' = "ended" /\ endedBy' = "launch"
                /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>>

Next == \/ \E c \in Callers, s \in Signals, claim \in BOOLEAN : Create(c, s, claim)
        \/ Put \/ MarkSet \/ AgentEdit \/ OwnerAsksCancel \/ ReasonGone
        \/ DropJob \/ EndRow \/ SweepNoJob \/ SettleStale \/ SweepEndedJob \/ Fire \/ LaunchRefuse

Spec == Init /\ [][Next]_vars /\ WF_vars(SettleStale) /\ WF_vars(SweepEndedJob)

TypeOK == /\ state \in {"none", "setting", "set", "ended"} /\ creator \in Callers \cup {"none"} /\ signal \in Signals
          /\ eng \in {"none", "plain", "powers"} /\ endedBy \in {"none", "cancel", "launch"}

\* Only an owner token creates one.
OnlyOwnerCreates == state # "none" => creator = "owner"
\* owner_requested comes only from what the host sees (an app message of the owner's, a tty, an owner's routine).
OwnerReqFromHost == ownerReq => signal \in HostSignals
\* F1: no engine starts for a row that is not live when the launch asks.
NoEngineForEnded == eng # "none" => engState = "set"
\* F2: an engine gets the row's powers only while the job is as the row set it.
PowersOnlyWhileMatch == eng = "powers" => engMatch
\* Cancel and sweep leave no live job under the row they ended (drop first, then end).
NoLiveJobUnderEndedRow == endedBy = "cancel" => ~(state = "ended" /\ Match)

\* F3: a row never stays `setting` (the sweep settles it).
SettlesSetting == [](state = "setting" => <>(state # "setting"))
\* F4: an ended row's job is gone by a later sweep (or it was edited into a plain job).
EndedJobGoes == [](state = "ended" /\ Match => <>(~Match))
=============================================================================
