---- MODULE SendRecord ----
\* From the architect's review of #2190 (account-switch-stable, 2026-12-23); rows sr-* in checks.tsv. 2026-12-27: a restart from
\* "received" is a resume that answers, or the message is held as "unfinished" (the resume cannot run or ends with no answer).
\* The host's send record is coded (serve/host/src/agent/bot/sendrec.rs, listed in drift.sh, which says what is not modelled).
\* The host's write-ahead send record: one message, attempts chosen by the person, host crashes, an engine that
\* outlives the host, limit refusals with and without work done, two devices that tap Retry.
EXTENDS Naturals, FiniteSets
CONSTANTS MaxAtt, MaxCrash, MaxDeath, MaxLimit,
          Record,       \* TRUE: the record exists and boot reads it. FALSE: today, "sent" from the start, always resumed
          SaveFirst,    \* TRUE: "sending" is saved before the write. FALSE: after it
          LimitIsSign,  \* TRUE: a refusal's error answer counts as received (broken)
          RetryCas, RetryWaits,
          MoveWithWork, \* TRUE: a limit after work still moves account (broken)
          MarkSilent,   \* FALSE: a resume that ends with no answer says nothing on the message (broken: the old host)
          BootChecksFinal \* FALSE: boot does not look for an answer already final (broken)
Att == 1..MaxAtt
VARIABLES att,     \* the current attempt
          up, pc,  \* the host's step: idle, start, saved, wrote, wait, resume
    said,    \* a final answer to the attempt is in the chat
          rec,     \* durable: none, starting, sending, received
          show,    \* durable entry: busy, done, notsent, maybe, failed, resumed, unfinished
          eng,     \* attempts whose engine process lives (the claim's writer)
          wire,    \* a prompt in the pipe, not read yet
          took,    \* took[a]: how often an engine accepted a's prompt and it was not refused empty
          worked,  \* effects in the current process
          ans,     \* what the engine has said and the host has not handled: none, sign, end, limit
          taps, born, crashes, deaths, limits
vars == <<att, up, pc, rec, show, said, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
Shown == {"notsent", "maybe", "failed", "unfinished"}

Init == /\ att = 1 /\ up = TRUE /\ pc = "start" /\ rec = "starting" /\ show = "busy" /\ eng = {}
        /\ wire = FALSE /\ took = [a \in Att |-> 0] /\ worked = FALSE /\ ans = "none" /\ taps = [d \in 1..2 |-> 0]
        /\ born = [a \in Att |-> 0] /\ crashes = 0 /\ deaths = 0 /\ limits = 0 /\ said = FALSE

\* Claim and engine ready: nothing is written yet. The lock: a retry waits for the old engine.
Ready == /\ up /\ pc = "start" /\ att \notin eng
         /\ RetryWaits => eng = {}
         /\ eng' = eng \cup {att} /\ worked' = FALSE /\ ans' = "none" /\ wire' = FALSE
         /\ UNCHANGED <<said, att, up, pc, rec, show, took, taps, born, crashes, deaths, limits>>
Save == /\ up /\ SaveFirst /\ pc = "start" /\ att \in eng
        /\ rec' = "sending" /\ pc' = "saved"
        /\ UNCHANGED <<said, att, up, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
Write == /\ up /\ att \in eng /\ pc = (IF SaveFirst THEN "saved" ELSE "start")
         /\ wire' = TRUE /\ pc' = (IF SaveFirst THEN "wait" ELSE "wrote")
         /\ UNCHANGED <<said, att, up, rec, show, eng, took, worked, ans, taps, born, crashes, deaths, limits>>
SaveLate == /\ up /\ pc = "wrote" /\ rec' = "sending" /\ pc' = "wait"
            /\ UNCHANGED <<said, att, up, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>

\* The engine. It may read the pipe after the host is gone.
Take == /\ att \in eng /\ wire /\ wire' = FALSE /\ took' = [took EXCEPT ![att] = @ + 1]
        /\ \E w \in BOOLEAN : worked' = w
        /\ ans' = "sign"
        /\ UNCHANGED <<said, att, up, pc, rec, show, eng, taps, born, crashes, deaths, limits>>
Refuse == /\ att \in eng /\ wire /\ limits < MaxLimit /\ limits' = limits + 1
          /\ wire' = FALSE /\ ans' = "limit" /\ worked' = FALSE
          /\ UNCHANGED <<said, att, up, pc, rec, show, eng, took, taps, born, crashes, deaths>>
LimitLater == /\ att \in eng /\ took[att] > 0 /\ ans \in {"sign", "none"} /\ ~wire /\ pc = "wait"
              /\ limits < MaxLimit /\ limits' = limits + 1 /\ ans' = "limit"
              /\ UNCHANGED <<said, att, up, pc, rec, show, eng, wire, took, worked, taps, born, crashes, deaths>>
End == /\ att \in eng /\ took[att] > 0 /\ ans = "sign" /\ ans' = "end"
       /\ UNCHANGED <<said, att, up, pc, rec, show, eng, wire, took, worked, taps, born, crashes, deaths, limits>>
Die == /\ eng # {} /\ deaths < MaxDeath /\ deaths' = deaths + 1
       /\ \E a \in eng : eng' = eng \ {a}
       /\ UNCHANGED <<said, att, up, pc, rec, show, wire, took, worked, ans, taps, born, crashes, limits>>

\* The host handles what it hears.
Sign == /\ up /\ pc = "wait" /\ ans = "sign" /\ rec = "sending" /\ rec' = "received"
        /\ UNCHANGED <<said, att, up, pc, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
\* The answer is marked final before the record goes: a host that stops between the two is in Boot with both.
Final == /\ up /\ pc = "wait" /\ ans = "end" /\ ~said /\ said' = TRUE
         /\ UNCHANGED <<att, up, pc, rec, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
Finish == /\ up /\ pc = "wait" /\ ans = "end" /\ said /\ rec' = "none" /\ show' = "done" /\ pc' = "idle" /\ eng' = eng \ {att}
          /\ UNCHANGED <<said, att, up, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
LimitSign == /\ up /\ LimitIsSign /\ pc = "wait" /\ ans = "limit" /\ rec = "sending" /\ rec' = "received"
             /\ UNCHANGED <<said, att, up, pc, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
\* Out of usage. Nothing accepted, or accepted with no work: move, back to starting. Else a visible end.
Move == /\ up /\ pc = "wait" /\ ans = "limit" /\ (LimitIsSign => rec = "received")
        /\ eng' = eng \ {att} /\ ans' = "none"
        /\ IF worked /\ ~MoveWithWork
           THEN rec' = "none" /\ show' = "failed" /\ pc' = "idle" /\ UNCHANGED took
           ELSE /\ rec' = "starting" /\ pc' = "start" /\ UNCHANGED show
                /\ took' = IF worked THEN took ELSE [took EXCEPT ![att] = 0]
        /\ UNCHANGED <<said, att, up, wire, worked, taps, born, crashes, deaths, limits>>
\* The process died under this host: before the write it starts again, after it the end is visible.
SeeDeath == /\ up /\ att \notin eng /\ pc \in {"saved", "wrote", "wait"} /\ ans # "end"
            /\ rec' = "none" /\ show' = "failed" /\ pc' = "idle"
            /\ UNCHANGED <<said, att, up, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>

Crash == /\ up /\ crashes < MaxCrash /\ crashes' = crashes + 1 /\ up' = FALSE /\ pc' = "idle"
         /\ UNCHANGED <<said, att, rec, show, eng, wire, took, worked, ans, taps, born, deaths, limits>>
\* From "received" the host resumes, or holds the message when no resume can run (no saved session, another session than the
\* record's, too old).
Boot == /\ ~up /\ up' = TRUE
        /\ IF show # "busy" THEN UNCHANGED <<rec, show, pc>>
           ELSE IF ~Record THEN rec' = "none" /\ show' = "resumed" /\ UNCHANGED pc
           ELSE IF said /\ BootChecksFinal THEN rec' = "none" /\ show' = "done" /\ UNCHANGED pc
           ELSE IF rec = "received"
                THEN \/ pc' = "resume" /\ UNCHANGED <<rec, show>>
                     \/ rec' = "none" /\ show' = "unfinished" /\ UNCHANGED pc
                ELSE rec' = "none" /\ show' = (IF rec = "starting" THEN "notsent" ELSE "maybe") /\ UNCHANGED pc
        /\ UNCHANGED <<said, att, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
\* The resume: its answer is final, then the record goes; or it ends with no answer (it failed, the session it got was new).
ResumeFinal == /\ up /\ pc = "resume" /\ ~said /\ said' = TRUE
               /\ UNCHANGED <<att, up, pc, rec, show, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
ResumeDone == /\ up /\ pc = "resume" /\ said /\ rec' = "none" /\ show' = "resumed" /\ pc' = "idle"
              /\ UNCHANGED <<said, att, up, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
ResumeEnds == /\ up /\ pc = "resume" /\ ~said /\ rec' = "none" /\ pc' = "idle"
              /\ IF MarkSilent THEN show' = "unfinished" ELSE UNCHANGED show
              /\ UNCHANGED <<said, att, up, eng, wire, took, worked, ans, taps, born, crashes, deaths, limits>>
\* adopt: the claim of a turn this host does not run is ended by a kill, re-sent until the process is gone.
Kill == /\ up /\ \E a \in eng : (a # att \/ pc \in {"idle", "resume"}) /\ eng' = eng \ {a}
        /\ UNCHANGED <<said, att, up, pc, rec, show, wire, took, worked, ans, taps, born, crashes, deaths, limits>>

Tap(d) == /\ show \in Shown /\ taps[d] = 0 /\ taps' = [taps EXCEPT ![d] = att]
          /\ UNCHANGED <<said, att, up, pc, rec, show, eng, wire, took, worked, ans, born, crashes, deaths, limits>>
Retry(d) == /\ up /\ taps[d] # 0 /\ taps' = [taps EXCEPT ![d] = 0]
            /\ IF (RetryCas => show \in Shown /\ taps[d] = att) /\ pc = "idle" /\ att < MaxAtt
               THEN /\ born' = [born EXCEPT ![taps[d]] = @ + 1] /\ att' = att + 1 /\ pc' = "start" /\ said' = FALSE
                    /\ rec' = "starting" /\ show' = "busy" /\ wire' = FALSE /\ ans' = "none" /\ worked' = FALSE
               ELSE UNCHANGED <<born, att, pc, rec, show, said, wire, ans, worked>>
            /\ UNCHANGED <<up, eng, took, crashes, deaths, limits>>

Next == Ready \/ Save \/ Write \/ SaveLate \/ Take \/ Refuse \/ LimitLater \/ End \/ Die \/ Sign \/ Final \/ Finish
        \/ ResumeFinal \/ ResumeDone \/ ResumeEnds
        \/ LimitSign \/ Move \/ SeeDeath \/ Crash \/ Boot \/ Kill \/ \E d \in 1..2 : Tap(d) \/ Retry(d)
Spec == Init /\ [][Next]_vars /\ WF_vars(Ready) /\ WF_vars(Save) /\ WF_vars(Write) /\ WF_vars(SaveLate)
        /\ WF_vars(Take) /\ WF_vars(End) /\ WF_vars(Sign) /\ WF_vars(Final) /\ WF_vars(Finish)
        /\ WF_vars(ResumeFinal \/ ResumeEnds) /\ WF_vars(ResumeDone) /\ WF_vars(LimitSign) /\ WF_vars(Move)
        /\ WF_vars(SeeDeath) /\ WF_vars(Boot) /\ WF_vars(Kill)

\* An attempt's prompt is accepted at most once.
OnePrompt == \A a \in Att : took[a] <= 1
\* "Wasn't sent" is never a lie, and "continue where you left off" goes only to an agent that took the message.
NotSentTrue == show = "notsent" => took[att] = 0 /\ ~wire
ResumeKnown == (show = "resumed" \/ pc = "resume") => took[att] = 1
\* "Started on this but didn't finish" only for a prompt the engine took, and never beside a final answer.
UnfinishedTrue == show = "unfinished" => took[att] >= 1
NoMarkBesideAnswer == ~(said /\ show = "unfinished")
\* One tap on one shown line, one new attempt; two engines never live at once.
OneRetry == \A a \in Att : born[a] <= 1
OneWriter == Cardinality(eng) <= 1
\* Never silent: every history settles with an answer (the turn's or its resume's) or a line the person sees.
Settles == <>[](show # "busy")
\* Reachability witnesses (each must FAIL when checked as an invariant).
NeverMaybe == show # "maybe"
NeverRetried == ~(att = 2 /\ show = "done")
NeverMoved == ~(limits > 0 /\ show = "done")
NeverUnfinished == show # "unfinished"
NeverResumed == show # "resumed"
====
