---------------------------- MODULE GuestAccounts ----------------------------
(* A shared agent using an invited person's OWN connector account (guest-own-connectors design, 2026-12-08).
   One owner o, one agent, guests P. Each guest may connect one account of their own (a person-owned profile whose
   tokens the host holds, or a Composio connected account under a per-person user id: same shape here).
   The design, as Fix flags (all TRUE = the proposal; each FALSE = a broken variant TLC must catch):
     FinishFence  an OAuth finish lands only if the person is live and in the same start (epoch) the sign-in began in
     AllowInTx    the grant write re-reads the owner's switch and the person's state in its own transaction
     NoFallback   a guest run's connector comes only from agent@person, never the agent's own (owner) row
     PerCall      every call re-checks: person live, the grant still names the account the server started with
     GoneDeletes  remove/leave delete the person's own accounts (tokens), not only their grants
*)
EXTENDS Naturals, FiniteSets

CONSTANTS P, MaxE, MaxInc, MaxRuns,
          FinishFence, AllowInTx, NoFallback, PerCall, GoneDeletes

O == "o"                                  \* the owner; the owner's account is (O, 0), always live

VARIABLES status,   \* [P -> {"live","susp","gone"}]
          epoch,    \* [P -> 0..MaxE]  the person's start: bumped on remove/leave (a re-add is a new start)
          acct,     \* [P -> 0..MaxInc] 0 = no account; else the live incarnation of the person's own account
          nextInc,  \* incarnation counter (never reused)
          pending,  \* sign-ins in flight: [p, e]
          allow,    \* [P -> BOOLEAN] owner's switch: the agent may use p's own accounts, for p
          grant,    \* [P -> NoG \cup Acc] the agent@p row
          reqs,     \* split grant requests (only when ~AllowInTx): [p, inc]
          runs,     \* sessions: [p, acc] the account the server started with
          bad       \* ghost: set of violations seen at a call

NoG == [who |-> "none", inc |-> 0]
Acc == [who : P \cup {O}, inc : 0..MaxInc]
OwnerAcc == [who |-> O, inc |-> 0]

vars == <<status, epoch, acct, nextInc, pending, allow, grant, reqs, runs, bad>>

Init ==
  /\ status = [p \in P |-> "live"]
  /\ epoch = [p \in P |-> 0]
  /\ acct = [p \in P |-> 0]
  /\ nextInc = 1
  /\ pending = {}
  /\ allow = [p \in P |-> FALSE]
  /\ grant = [p \in P |-> NoG]
  /\ reqs = {}
  /\ runs = {}
  /\ bad = {}

AccLive(a) == IF a.who = O THEN TRUE ELSE acct[a.who] = a.inc /\ a.inc # 0

\* ---- the guest's side (their device)
StartSignIn(p) ==
  /\ status[p] = "live" /\ acct[p] = 0
  /\ Cardinality(pending) < 2
  /\ pending' = pending \cup {[p |-> p, e |-> epoch[p]]}
  /\ UNCHANGED <<status, epoch, acct, nextInc, allow, grant, reqs, runs, bad>>

FinishSignIn(s) ==
  /\ s \in pending
  /\ pending' = pending \ {s}
  /\ nextInc <= MaxInc
  /\ IF (~FinishFence \/ (status[s.p] = "live" /\ epoch[s.p] = s.e)) /\ acct[s.p] = 0
       THEN /\ acct' = [acct EXCEPT ![s.p] = nextInc]
            /\ nextInc' = nextInc + 1
       ELSE UNCHANGED <<acct, nextInc>>
  /\ UNCHANGED <<status, epoch, allow, grant, reqs, runs, bad>>

\* the guest asks that the agent use their account; with AllowInTx one step under the host lock
RequestGrant(p) ==
  /\ acct[p] # 0
  /\ IF AllowInTx
       THEN /\ status[p] = "live" /\ allow[p]
            /\ grant' = [grant EXCEPT ![p] = [who |-> p, inc |-> acct[p]]]
            /\ UNCHANGED reqs
       ELSE /\ status[p] = "live" /\ allow[p]          \* read now ...
            /\ Cardinality(reqs) < 2
            /\ reqs' = reqs \cup {[p |-> p, inc |-> acct[p]]}
            /\ UNCHANGED grant
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, allow, runs, bad>>

WriteGrant(r) ==                                        \* ... write later (broken variant only)
  /\ r \in reqs
  /\ reqs' = reqs \ {r}
  /\ grant' = [grant EXCEPT ![r.p] = [who |-> r.p, inc |-> r.inc]]
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, allow, runs, bad>>

Disconnect(p) ==          \* the guest takes their account back, no owner needed
  /\ status[p] = "live" /\ acct[p] # 0
  /\ acct' = [acct EXCEPT ![p] = 0]
  /\ grant' = [grant EXCEPT ![p] = NoG]
  /\ UNCHANGED <<status, epoch, nextInc, pending, allow, reqs, runs, bad>>

Gone(p) ==                \* the owner's remove, or the guest's leave
  /\ status[p] \in {"live", "susp"}
  /\ epoch[p] < MaxE
  /\ status' = [status EXCEPT ![p] = "gone"]
  /\ epoch' = [epoch EXCEPT ![p] = @ + 1]
  /\ grant' = [grant EXCEPT ![p] = NoG]
  /\ allow' = [allow EXCEPT ![p] = FALSE]
  /\ acct' = IF GoneDeletes THEN [acct EXCEPT ![p] = 0] ELSE acct
  /\ UNCHANGED <<nextInc, pending, reqs, runs, bad>>

\* ---- the owner's side
AllowOn(p) ==
  /\ status[p] = "live" /\ ~allow[p]
  /\ allow' = [allow EXCEPT ![p] = TRUE]
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, grant, reqs, runs, bad>>

AllowOff(p) ==            \* the switch off, or the agent unshared: its agent@p connector rows go in the same step
  /\ allow[p]
  /\ allow' = [allow EXCEPT ![p] = FALSE]
  /\ grant' = [grant EXCEPT ![p] = NoG]
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, reqs, runs, bad>>

Suspend(p) ==             \* revoke: rows untouched, refused at every read
  /\ status[p] = "live"
  /\ status' = [status EXCEPT ![p] = "susp"]
  /\ UNCHANGED <<epoch, acct, nextInc, pending, allow, grant, reqs, runs, bad>>

Undo(p) ==
  /\ status[p] = "susp"
  /\ status' = [status EXCEPT ![p] = "live"]
  /\ UNCHANGED <<epoch, acct, nextInc, pending, allow, grant, reqs, runs, bad>>

Readd(p) ==               \* a fresh invite after a remove/leave: a new start, nothing carried over
  /\ status[p] = "gone"
  /\ status' = [status EXCEPT ![p] = "live"]
  /\ UNCHANGED <<epoch, acct, nextInc, pending, allow, grant, reqs, runs, bad>>

\* ---- runs for a guest: the launch resolves, the server starts with one account, the host checks each call
Lookup(p) ==
  IF grant[p] # NoG /\ AccLive(grant[p]) THEN grant[p]
  ELSE IF ~NoFallback THEN OwnerAcc           \* the agent's own row (Kai's account)
  ELSE NoG

StartRun(p) ==
  /\ status[p] = "live"
  /\ Cardinality(runs) < MaxRuns
  /\ Lookup(p) # NoG
  /\ runs' = runs \cup {[p |-> p, acc |-> Lookup(p)]}
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, allow, grant, reqs, bad>>

Call(r) ==
  /\ r \in runs
  /\ AccLive(r.acc)                            \* tokens still exist (a deleted account can't be used by anyone)
  /\ (PerCall => (status[r.p] = "live" /\ grant[r.p] = r.acc))
  /\ bad' = bad
       \cup (IF r.acc.who # r.p THEN {"not-own"} ELSE {})
       \cup (IF status[r.p] # "live" THEN {"after-cut"} ELSE {})
       \cup (IF grant[r.p] # r.acc THEN {"no-grant"} ELSE {})
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, allow, grant, reqs, runs>>

EndRun(r) ==
  /\ r \in runs
  /\ runs' = runs \ {r}
  /\ UNCHANGED <<status, epoch, acct, nextInc, pending, allow, grant, reqs, bad>>

Next ==
  \/ \E p \in P : StartSignIn(p) \/ RequestGrant(p) \/ Disconnect(p) \/ Gone(p)
                  \/ AllowOn(p) \/ AllowOff(p) \/ Suspend(p) \/ Undo(p) \/ Readd(p) \/ StartRun(p)
  \/ \E s \in pending : FinishSignIn(s)
  \/ \E r \in reqs : WriteGrant(r)
  \/ \E r \in runs : Call(r) \/ EndRun(r)

Spec == Init /\ [][Next]_vars

\* ---- properties
TypeOK ==
  /\ status \in [P -> {"live", "susp", "gone"}]
  /\ acct \in [P -> 0..MaxInc]

\* G1 a guest's calls only ever use that guest's own account, never the owner's or another guest's
OwnOnly == "not-own" \notin bad
\* G2 no call for a guest after their revoke, remove or leave commits
NoCallAfterCut == "after-cut" \notin bad
\* G3 every call is covered by the agent@person row as it is now (a switch-off or disconnect stops the next call)
CallGranted == "no-grant" \notin bad
\* G4 a removed or departed guest has no account on the host, and a re-added one starts with none it didn't make again
NoAccountWhenGone == \A p \in P : status[p] = "gone" => acct[p] = 0
\* G5 a grant exists only while the owner's switch is on and the person is not gone, and names their live account
GrantNeedsAllow == \A p \in P : grant[p] # NoG =>
                       /\ allow[p] /\ status[p] # "gone"
                       /\ grant[p].who = p /\ acct[p] = grant[p].inc
=============================================================================
