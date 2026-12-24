---------------------------- MODULE GuestAccounts ----------------------------
(* A shared agent using an invited person's OWN connector account (guest-own-connectors design, 2026-12-08).
   One owner, one agent, guests P = 1..NP. Each guest may connect accounts of their own (a person-owned profile
   whose tokens the host holds, or a Composio connected account under a per-person user id: same shape here). A new
   sign-in replaces the older account (own_accounts.rs replace_older): the agent's row moves to the newer one (MoveGrant),
   then the older one goes (DropOld). They are two steps because a crash can sit between them. (The code keeps the newest
   that works; no account expires here, so the newest is kept.)

   v2 (2026-12-08, G7): people have ids that a rename changes. Rows are keyed by id as core.db keys them:
     grant[i]   the agent@<i> row (one agent, one connector): the profile incarnation it names, 0 = no row
     prof[inc]  the person id stored on profile inc, 0 = no profile
   person_rename (authority/revoke.rs:440) moves members, agent@old grants and the profiles' person in one write;
   canonical() (core/kernel/src/access.rs:189) maps an old id to the person's id now; ids are never reused
   (rename refuses any id in a was list, person_set refuses one, remove retires them all).

   The design, as Fix flags (all TRUE = the proposal; each FALSE = a broken variant TLC must catch):
     FinishFence    an OAuth/Composio finish lands only if the person is live and in the start the sign-in began in
     AllowInTx      the grant write re-reads the owner's switch and the person's state in its own transaction
     NoFallback     a guest run's connector comes only from agent@person, never the agent's own (owner) row
     PerCall        every call re-checks: person live, the row still names the account, the profile is the caller's
     (Not modelled: a guest who ends a contact they created stays live in the core, so a late sign-in can still make an
     account. It lasts until the next host pass, which ends it, and it can't be used: the switch is off, so no row
     names it.)
     GoneDeletes    the core's removal (forget_whole, a fresh start of a contact) deletes the person's own accounts
     EndDeletes     an End (Remove, a leave from either side, a cloud removal, a forget) deletes them whatever the core
                    keeps of the person: the host sweep reads every ended contact, on every pass (own_accounts.rs end_marks)
     RenameTogether a rename moves the profile's person and the agent@person key in the same write
     FinishCanon    a finish files the profile under canonical(id it carries), not the id as carried
     GrantCanon     myAccountUse writes agent@canonical(id), not agent@<the id the device sent>
     LookupCanon    the launch and the host check key the run by canonical(person), not the id they were handed
     NoReuse        a rename takes a fresh id, never someone's old one
     CutTurnsOff    the owner's removal of one agent@person row also turns that share's own_accounts off
     MoveFirst      a replaced account is dropped only once no row names it
   MaxMine bounds the accounts one person holds at once: 2 lets a new sign-in replace one; 1 (design-ren2 only, the slow
   row) is a person who never signs in again while they hold one, so that row stays the size CI can run.
*)
EXTENDS Naturals, FiniteSets

CONSTANTS NP, MaxE, MaxInc, MaxRuns, MaxRen, MaxMine,
          FinishFence, AllowInTx, NoFallback, PerCall, GoneDeletes, EndDeletes,
          RenameTogether, FinishCanon, GrantCanon, LookupCanon, NoReuse, CutTurnsOff, MoveFirst

P    == 1..NP
Ids  == 1..(NP + MaxRen)
Incs == 1..MaxInc
OA   == MaxInc + 1            \* the agent's own row: the owner's account, always live

VARIABLES status,   \* [P -> {"live","susp","ended","gone"}]; ended = suspended and the contact ended (no undo)
          epoch,    \* [P -> 0..MaxE] the person's start: bumped on remove/leave
          cur,      \* [P -> Ids] the person's id now
          was,      \* [P -> SUBSET Ids] the ids they had (people.was)
          nextId,   \* next fresh id
          prof,     \* [Incs -> 0..Max id] the person id on profile inc; 0 = none
          real,     \* ghost [Incs -> 0..NP]: whose browser consented to inc
          nextInc,  \* incarnation counter (never reused)
          pending,  \* sign-ins in flight: [p (ghost: who consents), id (what the host bound), e]
          allow,    \* [P -> BOOLEAN] owner's switch on the share row (members moves with a rename)
          grant,    \* [Ids -> 0..MaxInc] agent@<id> rows
          reqs,     \* split grant requests (only when ~AllowInTx): [key, inc]
          moves,    \* split rename (only when ~RenameTogether): grant keys still to move [from, to]
          runs,     \* sessions: [p, key (the id the run is keyed by), acc (the account the server started with)]
          bad,      \* ghost: violations seen at a call
          cutG      \* ghost: people whose agent@person row the owner cut since the owner last turned the switch on

vars == <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, runs, bad, cutG>>

Held(p) == was[p] \cup {cur[p]}
\* canonical(): the person whose id it is now, else the one who had it; 0 = nobody
Canon(i) == IF \E p \in P : cur[p] = i THEN CHOOSE p \in P : cur[p] = i
            ELSE IF \E p \in P : i \in was[p] THEN CHOOSE p \in P : i \in was[p]
            ELSE 0
\* what the person's own app lists (myAccounts: profiles whose person is their id now)
Mine(p) == {inc \in Incs : prof[inc] = cur[p]}

Init ==
  /\ status = [p \in P |-> "live"]
  /\ epoch = [p \in P |-> 0]
  /\ cur = [p \in P |-> p]
  /\ was = [p \in P |-> {}]
  /\ nextId = NP + 1
  /\ prof = [i \in Incs |-> 0]
  /\ real = [i \in Incs |-> 0]
  /\ nextInc = 1
  /\ pending = {}
  /\ allow = [p \in P |-> FALSE]
  /\ grant = [i \in Ids |-> 0]
  /\ reqs = {}
  /\ moves = {}
  /\ runs = {}
  /\ bad = {}
  /\ cutG = {}

\* ---- the guest's side (their device); d = the id the device or the host's pending record carries
StartSignIn(p, d) ==
  /\ status[p] = "live" /\ Cardinality(Mine(p)) < MaxMine
  /\ d \in Held(p)
  /\ Cardinality(pending) < 2
  /\ pending' = pending \cup {[p |-> p, id |-> d, e |-> epoch[p]]}
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, allow, grant, reqs, moves, runs, bad, cutG>>

FinishSignIn(s) ==
  LET q   == Canon(s.id)
      ok  == q # 0 /\ (~FinishFence \/ (status[q] = "live" /\ epoch[q] = s.e)) /\ Cardinality(Mine(q)) < MaxMine
      who == IF FinishCanon THEN cur[q] ELSE s.id
  IN /\ s \in pending
     /\ pending' = pending \ {s}
     /\ nextInc <= MaxInc
     /\ IF ok
          THEN /\ prof' = [prof EXCEPT ![nextInc] = who]
               /\ real' = [real EXCEPT ![nextInc] = s.p]
               /\ nextInc' = nextInc + 1
          ELSE UNCHANGED <<prof, real, nextInc, cutG>>
     /\ UNCHANGED <<status, epoch, cur, was, nextId, allow, grant, reqs, moves, runs, bad, cutG>>

\* myAccountUse: checks on canonical(d), the profile must be that person's; writes agent@key
RequestGrant(p, d) ==
  LET q   == Canon(d)
      key == IF GrantCanon THEN cur[q] ELSE d
  IN /\ d \in Held(p) /\ q # 0
     /\ \E inc \in Incs :
          /\ prof[inc] = cur[q]
          /\ status[q] = "live" /\ allow[q]
          /\ IF AllowInTx
               THEN /\ grant' = [grant EXCEPT ![key] = inc]
                    /\ UNCHANGED reqs
               ELSE /\ Cardinality(reqs) < 2                 \* read now, write later
                    /\ reqs' = reqs \cup {[key |-> key, inc |-> inc]}
                    /\ UNCHANGED grant
     /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, moves, runs, bad, cutG>>

WriteGrant(r) ==                                          \* broken variant only
  /\ r \in reqs
  /\ reqs' = reqs \ {r}
  /\ grant' = [grant EXCEPT ![r.key] = r.inc]
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, moves, runs, bad, cutG>>

Disconnect(p) ==          \* the guest takes an account back from their own list, no owner needed
  /\ status[p] = "live"
  /\ \E inc \in Mine(p) :
       /\ prof' = [prof EXCEPT ![inc] = 0]
       /\ grant' = [i \in Ids |-> IF grant[i] = inc THEN 0 ELSE grant[i]]
  /\ UNCHANGED <<status, epoch, cur, was, nextId, real, nextInc, pending, allow, reqs, moves, runs, bad, cutG>>

\* ---- the host's replace (any pass; no guest or owner step needed)
Newest(p) == CHOOSE i \in Mine(p) : \A j \in Mine(p) : j <= i

MoveGrant(p) ==           \* myAccountUse's write, by the host: the same checks, onto the newer account
  /\ status[p] = "live" /\ allow[p] /\ Mine(p) # {}
  /\ grant[cur[p]] \in Mine(p) \ {Newest(p)}
  /\ grant' = [grant EXCEPT ![cur[p]] = Newest(p)]
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, reqs, moves, runs, bad, cutG>>

DropOld(p) ==             \* a disconnect of the older one: it takes every row naming it
  /\ Mine(p) # {}
  /\ \E inc \in Mine(p) \ {Newest(p)} :
       LET named == \E i \in Ids : grant[i] = inc
       IN /\ MoveFirst => ~named
          /\ prof' = [prof EXCEPT ![inc] = 0]
          /\ grant' = [i \in Ids |-> IF grant[i] = inc THEN 0 ELSE grant[i]]
          /\ bad' = bad \cup (IF named THEN {"lost"} ELSE {})
  /\ UNCHANGED <<status, epoch, cur, was, nextId, real, nextInc, pending, allow, reqs, moves, runs, cutG>>

Gone(p) ==                \* the core's removal (person_remove: forget_whole, or a fresh start of the contact)
  /\ status[p] \in {"live", "susp", "ended"}
  /\ epoch[p] < MaxE
  /\ status' = [status EXCEPT ![p] = "gone"]
  /\ epoch' = [epoch EXCEPT ![p] = @ + 1]
  /\ grant' = [i \in Ids |-> IF i \in Held(p) THEN 0 ELSE grant[i]]   \* forget() under every id they went by (revoke.rs person_remove)
  /\ allow' = [allow EXCEPT ![p] = FALSE]
  /\ prof' = IF GoneDeletes                                \* P4: every id they went by
               THEN [i \in Incs |-> IF prof[i] \in Held(p) THEN 0 ELSE prof[i]]
               ELSE prof
  /\ UNCHANGED <<cur, was, nextId, real, nextInc, pending, reqs, moves, runs, bad, cutG>>

End(p) ==                 \* the owner's Remove, a leave from either side, a cloud removal: the contact ends, the core keeps the person
  /\ status[p] \in {"live", "susp"}
  /\ status' = [status EXCEPT ![p] = "ended"]
  /\ grant' = IF EndDeletes THEN [i \in Ids |-> IF i \in Held(p) THEN 0 ELSE grant[i]] ELSE grant
  /\ allow' = IF EndDeletes THEN [allow EXCEPT ![p] = FALSE] ELSE allow
  /\ prof' = IF EndDeletes                                \* every id they went by; no undo brings one back
               THEN [i \in Incs |-> IF prof[i] \in Held(p) THEN 0 ELSE prof[i]]
               ELSE prof
  /\ UNCHANGED <<epoch, cur, was, nextId, real, nextInc, pending, reqs, moves, runs, bad, cutG>>

\* ---- the owner's side
AllowOn(p) ==
  /\ status[p] = "live" /\ ~allow[p]
  /\ allow' = [allow EXCEPT ![p] = TRUE]
  /\ cutG' = cutG \ {p}
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, grant, reqs, moves, runs, bad>>

AllowOff(p) ==            \* the switch off, or the agent unshared: agent@<id now> goes in the same step
  /\ allow[p]
  /\ allow' = [allow EXCEPT ![p] = FALSE]
  /\ grant' = [grant EXCEPT ![cur[p]] = 0]
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, reqs, moves, runs, bad, cutG>>

\* the owner removes the one agent@person row (kith-auth revoke, the Mac's per-connector remove) without the switch.
\* CutTurnsOff: that act also turns own_accounts off, so only a fresh owner switch-on lets the guest connect again.
OwnerCut(p) ==
  /\ grant[cur[p]] # 0
  /\ grant' = [grant EXCEPT ![cur[p]] = 0]
  /\ allow' = IF CutTurnsOff THEN [allow EXCEPT ![p] = FALSE] ELSE allow
  /\ cutG' = cutG \cup {p}
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, reqs, moves, runs, bad>>

Suspend(p) ==             \* revoke: rows untouched, refused at every read
  /\ status[p] = "live"
  /\ status' = [status EXCEPT ![p] = "susp"]
  /\ UNCHANGED <<epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, runs, bad, cutG>>

Undo(p) ==
  /\ status[p] = "susp"
  /\ status' = [status EXCEPT ![p] = "live"]
  /\ UNCHANGED <<epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, runs, bad, cutG>>

Readd(p) ==               \* a fresh invite after a remove/leave: a new start, nothing carried over
  /\ status[p] \in {"gone", "ended"}
  /\ status' = [status EXCEPT ![p] = "live"]
  /\ UNCHANGED <<epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, runs, bad, cutG>>

\* person_rename: forget(new) first, then move. Split = the profiles move now, the grant keys in a later write.
NewIds == IF NoReuse THEN {nextId}
          ELSE {nextId} \cup ((UNION {was[q] : q \in P}) \ {cur[q] : q \in P})

Rename(p) ==
  /\ status[p] \in {"live", "susp"}
  /\ \E n \in NewIds :
       LET old == cur[p]
           g0  == [grant EXCEPT ![n] = 0]
       IN /\ n <= NP + MaxRen
          /\ nextId' = IF n = nextId THEN nextId + 1 ELSE nextId
          /\ cur' = [cur EXCEPT ![p] = n]
          /\ was' = [was EXCEPT ![p] = @ \cup {old}]
          /\ prof' = [i \in Incs |-> IF prof[i] = old THEN n ELSE prof[i]]
          /\ IF RenameTogether
               THEN /\ grant' = [g0 EXCEPT ![n] = grant[old], ![old] = 0]
                    /\ UNCHANGED moves
               ELSE /\ grant' = g0
                    /\ moves' = moves \cup {[from |-> old, to |-> n]}
  /\ UNCHANGED <<status, epoch, real, nextInc, pending, allow, reqs, runs, bad, cutG>>

FollowMove(m) ==          \* broken variant only: the grant keys catch up
  /\ m \in moves
  /\ moves' = moves \ {m}
  /\ grant' = [grant EXCEPT ![m.to] = grant[m.from], ![m.from] = 0]
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, reqs, runs, bad, cutG>>

\* ---- runs for a guest: the launch resolves (granted), the server starts with one account, the host checks each call.
\* d = the id the launch was handed (KITH_PERSON; the host may hand a first id).
StartRun(p, d) ==
  LET key == IF LookupCanon THEN cur[p] ELSE d
      g   == grant[key]
      acc == IF g # 0 /\ prof[g] = key THEN g               \* the row, and its profile is the run's person
             ELSE IF ~NoFallback THEN OA                    \* the agent's own row (the owner's account)
             ELSE 0
  IN /\ status[p] = "live" /\ d \in Held(p)
     /\ Cardinality(runs) < MaxRuns
     /\ acc # 0
     /\ runs' = runs \cup {[p |-> p, key |-> key, acc |-> acc]}
     /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, bad, cutG>>

Call(r) ==
  /\ r \in runs
  /\ IF r.acc = OA THEN TRUE ELSE prof[r.acc] # 0         \* tokens still exist
  /\ (PerCall => /\ status[r.p] = "live"
                 /\ grant[r.key] = r.acc
                 /\ prof[r.acc] = r.key)                    \* decide: the profile's person is the caller
  /\ bad' = bad
       \cup (IF r.acc = OA \/ real[r.acc] # r.p THEN {"not-own"} ELSE {})
       \cup (IF status[r.p] # "live" THEN {"after-cut"} ELSE {})
       \cup (IF grant[cur[r.p]] # r.acc THEN {"no-grant"} ELSE {})
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, runs, cutG>>

EndRun(r) ==
  /\ r \in runs
  /\ runs' = runs \ {r}
  /\ UNCHANGED <<status, epoch, cur, was, nextId, prof, real, nextInc, pending, allow, grant, reqs, moves, bad, cutG>>

Next ==
  \/ \E p \in P : \/ Disconnect(p) \/ Gone(p) \/ AllowOn(p) \/ AllowOff(p) \/ OwnerCut(p)
                  \/ End(p) \/ Suspend(p) \/ Undo(p) \/ Readd(p) \/ Rename(p)
                  \/ \E d \in Held(p) : StartSignIn(p, d) \/ RequestGrant(p, d) \/ StartRun(p, d)
  \/ \E p \in P : MoveGrant(p) \/ DropOld(p)
  \/ \E s \in pending : FinishSignIn(s)
  \/ \E r \in reqs : WriteGrant(r)
  \/ \E m \in moves : FollowMove(m)
  \/ \E r \in runs : Call(r) \/ EndRun(r)

Spec == Init /\ [][Next]_vars

\* ---- properties
TypeOK ==
  /\ status \in [P -> {"live", "susp", "ended", "gone"}]
  /\ cur \in [P -> Ids]
  /\ prof \in [Incs -> 0..(NP + MaxRen)]
  /\ grant \in [Ids -> 0..MaxInc]

\* G1 a guest's calls only ever use that guest's own account, never the owner's or another guest's
OwnOnly == "not-own" \notin bad
\* G2 no call for a guest after their revoke, remove or leave commits
NoCallAfterCut == "after-cut" \notin bad
\* G3 every call is covered by the person's agent@person row as it is now
CallGranted == "no-grant" \notin bad
\* G4 a removed or departed guest has no account on the host, and no late finish makes one
NoAccountWhenGone == \A p \in P : status[p] \in {"gone", "ended"} => \A i \in Incs : real[i] = p => prof[i] = 0
\* G5 a row exists only while the owner's switch is on for its person, who is not gone, and names their live account
GrantNeedsAllow == \A i \in Ids : grant[i] # 0 =>
                     LET q == Canon(i) IN
                       /\ q # 0 /\ allow[q] /\ status[q] \notin {"gone", "ended"}
                       /\ prof[grant[i]] # 0 /\ real[grant[i]] = q
\* G7 a rename keeps them together: every row is keyed by a person's id now and names a profile filed under that id;
\*    every live profile is filed under the id now of the person who consented (so their list shows it)
RenamedTogether ==
  /\ \A i \in Ids : grant[i] # 0 => (\E p \in P : cur[p] = i) /\ prof[grant[i]] = i
  /\ \A i \in Incs : prof[i] # 0 => real[i] \in P /\ prof[i] = cur[real[i]]
\* replacing an account never takes an agent's row away: it names the newer one before the older one goes
NoAccessLost == "lost" \notin bad
\* G8 an owner's cut of an agent@person row sticks: the guest can't write it back until the owner turns the switch on
\*    again (AccountGrants A2Cut, for the rows the guest writes)
OwnerCutSticks == \A p \in cutG : grant[cur[p]] = 0
=============================================================================
