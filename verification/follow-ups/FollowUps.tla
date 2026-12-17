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
(*     the sweep;                                                              *)
(*   - a replace: a create with the same key while the row is live (its own    *)
(*     fired run setting the next one) makes a second row on the SAME job id;  *)
(*     the first ends `replaced`. The second ends fired only once its own time *)
(*     has run, never by the first's run;                                      *)
(*   - the sweep ending a row `fired` from the job's last run, which the core   *)
(*     keeps by job id (so it outlives a replace): only a run of the row's own *)
(*     time (its slot) counts;                                                 *)
(*   - the run's end marking its row fired (sched_launch.rs Fired, the outbox's *)
(*     reply in run_outbox.rs): by the row the run fired for, never by job id; *)
(*   - an owner run on a channel's group thread (other people's text in its    *)
(*     context): its token names the room, so the create is refused.           *)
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
          MarkById,     \* TRUE: the run's end marks the row it fired for; FALSE: the live row of the job id
          ChannelRoom,  \* TRUE: an owner channel run in a group carries room=<group> (runauth owner_group_room)
          LiveHold,     \* TRUE: the sweep keeps a job a `replaced` row or a live row holds (sweep.rs ended-row pass)
          SlotCheck,    \* TRUE: the job's last run counts only for the row whose time it ran (sweep.rs ran)
          MaxEdits

\* ownerGroup: the owner's own token, from a channel run on a group thread (others' text steers it).
Callers == {"owner", "ownerGroup", "guest", "bot", "room"}
\* What the host can see of the run: an owner's app message, a tty, an owner's routine, the owner's one-to-one channel
\* thread (owner_channel on the token); or nothing.
Signals == {"app", "term", "routine", "channel", "none"}
HostSignals == {"app", "term", "routine", "channel"}
\* The two triggers a replace may set: the same time as the first row (0), or a new one (2, past any agent edit).
Times == {0, 2}
\* No run of the job yet; otherwise lastSlot is the trigger time of its last run.
NoRun == 100

VARIABLES state,      \* "none" | "setting" | "set" | "ended"
          creator, signal, ownerReq,
          rT, rK,     \* the trigger and task the row set (versions)
          jx, jT, jK, \* the job exists; its trigger and task
          edits, gone, cancelAsked, cancelPc, endedBy,
          eng, engState, engMatch,
          runEnded,   \* the fired run is over (its end marked a row)
          s2, rT2, end2, \* the replacing row: "none" | "set" | "ended"; its trigger; how it ended ("none" | "fired")
          lastSlot      \* the core's last run of the job (sched runs are by agent and job id): the time it ran, or NoRun

vars == <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch,
          runEnded, s2, rT2, end2, lastSlot>>
r2 == <<runEnded, s2, rT2, end2, lastSlot>>

Match == jx /\ jT = rT /\ jK = rK
\* The job is as the replacing row set it (same task as the first: rK).
Match2 == jx /\ jT = rT2 /\ jK = rK

Init == /\ state = "none" /\ creator = "none" /\ signal = "none" /\ ownerReq = FALSE
        /\ rT = 0 /\ rK = 0 /\ jx = FALSE /\ jT = 0 /\ jK = 0 /\ edits = 0
        /\ gone = FALSE /\ cancelAsked = FALSE /\ cancelPc = "idle" /\ endedBy = "none"
        /\ eng = "none" /\ engState = "none" /\ engMatch = FALSE
        /\ runEnded = FALSE /\ s2 = "none" /\ rT2 = 0 /\ end2 = "none" /\ lastSlot = NoRun

Create(c, s, claim) ==
  /\ state = "none"
  /\ (AnyCaller \/ c = "owner" \/ (c = "ownerGroup" /\ ~ChannelRoom))
  /\ state' = "setting" /\ creator' = c /\ signal' = s
  /\ ownerReq' = IF TrustClaim THEN (s \in HostSignals \/ claim) ELSE s \in HostSignals
  /\ UNCHANGED <<rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

Put == /\ state = "setting" /\ ~jx
       /\ jx' = TRUE /\ jT' = rT /\ jK' = rK
       /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

MarkSet == /\ state = "setting" /\ Match
           /\ state' = "set"
           /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

\* The agent edits the job's trigger or task in its own jobs.json.
AgentEdit == /\ jx /\ edits < MaxEdits
             /\ edits' = edits + 1
             /\ \/ jT' = jT + 1 /\ jK' = jK
                \/ jK' = jK + 1 /\ jT' = jT
             /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

\* The environment: Kai cancels in Routines, or the reason is gone (source deleted, card answered, expires_at).
OwnerAsksCancel == /\ ~cancelAsked /\ cancelAsked' = TRUE
                   /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2
ReasonGone == /\ ~gone /\ gone' = TRUE
              /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

Wants == cancelAsked \/ gone

\* Cancel or sweep of a set row whose job is still its own: two steps, in the order DropFirst says.
DropJob == /\ Wants /\ cancelPc = "idle"
           /\ IF DropFirst THEN state = "set" ELSE (state = "ended" /\ endedBy = "cancel")
           /\ jx' = IF Match THEN FALSE ELSE jx
           /\ cancelPc' = "dropped"
           /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jT, jK, edits, gone, cancelAsked, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2
EndRow == /\ state = "set" /\ Wants
          /\ IF DropFirst THEN cancelPc = "dropped" ELSE cancelPc = "idle"
          /\ state' = "ended" /\ endedBy' = "cancel"
          /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>> /\ UNCHANGED r2

\* A set row whose job is gone or edited ends (an edited job is a plain job now: it is not dropped).
SweepNoJob == /\ state = "set" /\ ~Match
              /\ state' = "ended" /\ endedBy' = "cancel"
              /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>> /\ UNCHANGED r2

\* A row left `setting` (a crash between its row and its mark): the job is there as written, or it never was.
SettleStale == /\ Settle /\ state = "setting"
               /\ IF Match THEN state' = "set" ELSE state' = "ended"
               /\ endedBy' = IF Match THEN endedBy ELSE "cancel"
               /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>> /\ UNCHANGED r2

\* The sweep drops the job an ended row left behind (a launch ended the row).
\* Not a row ended `replaced`, nor a job a live row holds (the same job id, a replace with the same time and task).
SweepEndedJob == /\ EndedSweep /\ state = "ended" /\ Match /\ (~LiveHold \/ (endedBy # "replaced" /\ s2 # "set"))
                 /\ jx' = FALSE
                 /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>> /\ UNCHANGED r2

Valid == state = "set" /\ Match /\ ~gone

\* The core fires the job: the launch asks the row first.
Fire == /\ jx /\ eng = "none"
        /\ IF LaunchChecks THEN Valid ELSE TRUE
        /\ eng' = IF ownerReq /\ state = "set" /\ (~MatchPowers \/ Match) THEN "powers" ELSE "plain"
        /\ engState' = state /\ engMatch' = Match
        /\ lastSlot' = jT
        /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, runEnded, s2, rT2, end2>>
\* A row no longer valid ends at the launch (the job is the sweep's to drop).
LaunchRefuse == /\ LaunchChecks /\ jx /\ eng = "none" /\ state = "set" /\ ~Valid
                /\ state' = "ended" /\ endedBy' = "launch"
                /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>> /\ UNCHANGED r2

\* An owner run sets the same key while the row is live (create.rs: one LOCK over row, job write and mark): the job keeps its
\* id and takes the new trigger, the new row is set and the first ends `replaced` in one transaction (fu_mark_set).
\* A time that has already run is past, and a create refuses a past time (caps::judge).
Replace(t) == /\ state = "set" /\ s2 = "none" /\ t # lastSlot
              /\ jx' = TRUE /\ jT' = t /\ jK' = rK
              /\ s2' = "set" /\ rT2' = t
              /\ state' = "ended" /\ endedBy' = "replaced"
              /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch,
                             runEnded, end2, lastSlot>>

\* The fired run ends (the Fired guard is dropped; the outbox's reply marks the same way): its row ends fired if still live.
RunEnd == /\ eng # "none" /\ ~runEnded
          /\ runEnded' = TRUE
          /\ IF MarkById \/ state = "set"
                THEN /\ state' = IF state = "set" THEN "ended" ELSE state
                     /\ endedBy' = IF state = "set" THEN "fired" ELSE endedBy
                     /\ UNCHANGED <<s2, end2>>
                \* By job id: the live row of the job is the replacing one.
                ELSE /\ s2' = IF s2 = "set" THEN "ended" ELSE s2
                     /\ end2' = IF s2 = "set" THEN "fired" ELSE end2
                     /\ UNCHANGED <<state, endedBy>>
          /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch,
                         rT2, lastSlot>>

\* The core runs the job at the replacing row's time (what that run's launch does is the first row's story again).
Fire2 == /\ s2 = "set" /\ Match2
         /\ lastSlot' = rT2
         /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch,
                        runEnded, s2, rT2, end2>>

\* The sweep ends a live row `fired` when the job's last run is over, whether or not its launch marked it. The code also waits
\* for that run's turn to be done (sweep.rs ran: last.state = "done", not queued, parked or failed); left out here, since it
\* only takes sweep steps away and no fairness rests on these two.
SweepFiredByLast == /\ state = "set" /\ Match /\ lastSlot # NoRun /\ (~SlotCheck \/ lastSlot = rT)
                    /\ state' = "ended" /\ endedBy' = "fired"
                    /\ UNCHANGED <<creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, eng, engState, engMatch>> /\ UNCHANGED r2
SweepFiredByLast2 == /\ s2 = "set" /\ Match2 /\ lastSlot # NoRun /\ (~SlotCheck \/ lastSlot = rT2)
                     /\ s2' = "ended" /\ end2' = "fired"
                     /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jx, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch,
                                    runEnded, rT2, lastSlot>>

\* The sweep drops the job an ended replacing row left behind.
SweepEndedJob2 == /\ EndedSweep /\ s2 = "ended" /\ Match2
                  /\ jx' = FALSE
                  /\ UNCHANGED <<state, creator, signal, ownerReq, rT, rK, jT, jK, edits, gone, cancelAsked, cancelPc, endedBy, eng, engState, engMatch>>
                  /\ UNCHANGED r2

Next == \/ \E c \in Callers, s \in Signals, claim \in BOOLEAN : Create(c, s, claim)
        \/ Put \/ MarkSet \/ AgentEdit \/ OwnerAsksCancel \/ ReasonGone
        \/ DropJob \/ EndRow \/ SweepNoJob \/ SettleStale \/ SweepEndedJob \/ Fire \/ LaunchRefuse
        \/ \E t \in Times : Replace(t)
        \/ RunEnd \/ SweepEndedJob2
        \/ Fire2 \/ SweepFiredByLast \/ SweepFiredByLast2

Spec == Init /\ [][Next]_vars /\ WF_vars(SettleStale) /\ WF_vars(SweepEndedJob) /\ WF_vars(SweepEndedJob2)

TypeOK == /\ state \in {"none", "setting", "set", "ended"} /\ creator \in Callers \cup {"none"} /\ signal \in Signals
          /\ eng \in {"none", "plain", "powers"} /\ endedBy \in {"none", "cancel", "launch", "fired", "replaced"}
          /\ s2 \in {"none", "set", "ended"} /\ end2 \in {"none", "fired"} /\ rT2 \in Times
          /\ lastSlot \in Nat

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

\* M1: the replacing row ends fired only when its own time ran, never by the run of the row it replaced.
ReplacementNotFiredByOther == end2 = "fired" => lastSlot = rT2
LiveReplacementKeepsJob == s2 = "set" => jx

\* F3: a row never stays `setting` (the sweep settles it).
SettlesSetting == [](state = "setting" => <>(state # "setting"))
\* F4: an ended row's job is gone by a later sweep (or it was edited into a plain job).
\* (Not while a replacing row was made: that row holds the job, or the job is its leftover.)
EndedJobGoes == [](state = "ended" /\ Match /\ s2 = "none" => <>(~Match))
EndedJobGoes2 == [](s2 = "ended" /\ Match2 => <>(~Match2))
=============================================================================
