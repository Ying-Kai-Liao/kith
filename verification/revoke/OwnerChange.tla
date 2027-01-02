----------------------------- MODULE OwnerChange -----------------------------
\* A pause survives a change of owner (decisions 2026-12-31 and 2027-01-01). RevokeDoors.tla has one owner for good; here the
\* Mac's account can be deleted, the Mac can leave it, and a second account can take it. One person P with a Kith account,
\* one Mac, two accounts that may each pause P. Code: serve/host/src/remote/members.rs (apply_revoked_with, maker rows in
\* store/pause_makers.rs), remote/cloud.rs (pull, cloud_owner), remote/owner.rs (the pin), api/people.rs (revoke_person),
\* serve/cloud/src/routes/invites.ts (revokedOf: the list of the account that owns the Mac NOW).
\* A pull is one step, but for one that read P's row before an undo and applies it after (LateRead, LateApply): the next pull
\* lifts that pause only if its maker is known, so the rows move in the flip's own AUTH_WRITES hold (RowsHeld).
\* Left out: the other late pull, one that read no row before a pause is pressed here and gives P back after it (the next
\* pull pauses P again, unless the owner changes in between); other Macs' own state, a failed write, the upgrade's seeding
\* of the rows (a Rust test has it).
EXTENDS Naturals

CONSTANTS MaxOps,
          Lift,  \* when a pull whose list leaves P out gives P back:
                 \* "sole" the code: the trusted owner's row is the only one; "any": its row is among them;
                 \* "pinned": whenever the cloud names the pinned owner; "today": always
          RowsHeld \* TRUE the code: an undo here takes the makers' rows in the hold that gives P back; FALSE: after it

Accounts == {"a", "b"}
NoOne == "none"
Here == "here"     \* a pause made on this Mac while no account owned it

VARIABLES owner,   \* whom the cloud names as the Mac's owner
          pin,     \* whom the host trusts (moved only by someone at this Mac)
          row,     \* row[x]: the cloud's revocation row of account x for P
          paused,  \* kith-auth: P reaches nothing
          makers,  \* the host's rows: whose pauses stand here
          late,    \* whose row for P a pull has read and not applied yet; NoOne: no such pull
          dropping, \* an undo gave P back and has yet to take the rows (only when ~RowsHeld)
          due,     \* ghost: pauses applied here that neither their maker undid nor a press here lifted
          ops

vars == <<owner, pin, row, paused, makers, late, dropping, due, ops>>
lateV == <<late, dropping>>

Init == /\ owner = "a" /\ pin = "a" /\ row = [x \in Accounts |-> FALSE]
        /\ paused = FALSE /\ makers = {} /\ due = {} /\ ops = 0 /\ late = NoOne /\ dropping = FALSE

Op == ops < MaxOps /\ ops' = ops + 1

\* The account is deleted, the Mac leaves it, or another account claims the Mac. The rows stay in the cloud.
OwnerMoves == Op /\ \E o \in (Accounts \cup {NoOne}) \ {owner} : owner' = o
              /\ UNCHANGED <<pin, row, paused, makers, due, lateV>>
\* Someone at this Mac confirms the change, or signed the claim.
Confirm == pin # owner /\ pin' = owner /\ UNCHANGED <<owner, row, paused, makers, due, ops, lateV>>

PauseElsewhere(x) == Op /\ ~row[x] /\ row' = [row EXCEPT ![x] = TRUE]
                     /\ UNCHANGED <<owner, pin, paused, makers, due, lateV>>
UndoElsewhere(x)  == Op /\ row[x] /\ row' = [row EXCEPT ![x] = FALSE] /\ due' = due \ {x}
                     /\ UNCHANGED <<owner, pin, paused, makers, lateV>>

\* A press here: through the cloud when it names an owner, on this Mac alone when it names none.
PausePress == Op /\ paused' = TRUE
              /\ LET m == IF owner = NoOne THEN Here ELSE owner
                 IN /\ makers' = makers \cup {m} /\ due' = due \cup {m}
                    /\ row' = [x \in Accounts |-> row[x] \/ x = owner]
              /\ UNCHANGED <<owner, pin, lateV>>
UndoPress  == Op /\ paused /\ ~dropping /\ paused' = FALSE /\ due' = {}
              /\ makers' = (IF RowsHeld THEN {} ELSE makers) /\ dropping' = ~RowsHeld
              /\ row' = [x \in Accounts |-> row[x] /\ x # owner]
              /\ UNCHANGED <<owner, pin, late>>
DropRows   == dropping /\ dropping' = FALSE /\ makers' = {} /\ UNCHANGED <<owner, pin, row, paused, late, due, ops>>

Listed == owner # NoOne /\ row[owner]
Trusted == owner = pin
Gives == CASE Lift = "sole"   -> Trusted /\ makers = {owner}
           [] Lift = "any"    -> Trusted /\ owner \in makers
           [] Lift = "pinned" -> Trusted /\ owner # NoOne
           [] Lift = "today"  -> TRUE
Pull == /\ IF Listed
             THEN paused' = TRUE /\ makers' = makers \cup {owner} /\ due' = due \cup {owner}
             ELSE /\ paused' = (paused /\ ~Gives)
                  /\ makers' = (IF Trusted THEN makers \ {owner} ELSE makers)
                  /\ UNCHANGED due
        /\ late = NoOne   \* one pull at a time (Cloud::pulling)
        /\ UNCHANGED <<owner, pin, row, ops, lateV>>
\* A pull that read P's row, and what happens before it pauses P. An account that took its row back meanwhile is not owed it.
LateRead  == Listed /\ late = NoOne /\ late' = owner /\ UNCHANGED <<owner, pin, row, paused, makers, dropping, due, ops>>
LateApply == /\ late # NoOne /\ late' = NoOne /\ paused' = TRUE /\ makers' = makers \cup {late}
             /\ due' = (IF row[late] THEN due \cup {late} ELSE due)
             /\ UNCHANGED <<owner, pin, row, dropping, ops>>

Next == OwnerMoves \/ Confirm \/ PausePress \/ UndoPress \/ DropRows \/ Pull \/ LateRead \/ LateApply
        \/ \E x \in Accounts : PauseElsewhere(x) \/ UndoElsewhere(x)

Spec == Init /\ [][Next]_vars /\ WF_vars(Pull) /\ WF_vars(LateApply) /\ WF_vars(DropRows)

TypeOK == /\ owner \in Accounts \cup {NoOne} /\ pin \in Accounts \cup {NoOne} /\ row \in [Accounts -> BOOLEAN]
          /\ late \in Accounts \cup {NoOne} /\ dropping \in BOOLEAN
          /\ paused \in BOOLEAN /\ makers \subseteq Accounts \cup {Here} /\ due \subseteq Accounts \cup {Here}
\* A pause ends only by an undo from the account that made it, or by a press at this Mac.
PauseHolds == due # {} => paused
\* A pause here always has a maker: one with none is a pause no pull ever lifts.
HasMaker == paused => makers # {}
\* And the maker's undo does end it: with the one maker owning the Mac and its row gone, a pull gives P back.
UndoLifts == [](( paused /\ Trusted /\ makers = {owner} /\ ~Listed) =>
                 <>(~paused \/ ~Trusted \/ makers # {owner} \/ Listed))
=============================================================================
