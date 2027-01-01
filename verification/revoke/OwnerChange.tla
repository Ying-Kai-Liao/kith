----------------------------- MODULE OwnerChange -----------------------------
\* A pause survives a change of owner (decisions 2026-12-31 and 2027-01-01). RevokeDoors.tla has one owner for good; here the
\* Mac's account can be deleted, the Mac can leave it, and a second account can take it. One person P with a Kith account,
\* one Mac, two accounts that may each pause P. Code: serve/host/src/remote/members.rs (apply_revoked_with, maker rows in
\* store/pause_makers.rs), remote/cloud.rs (pull, cloud_owner), remote/owner.rs (the pin), api/people.rs (revoke_person),
\* serve/cloud/src/routes/invites.ts (revokedOf: the list of the account that owns the Mac NOW).
\* Left out: a pull is one step (one that read the cloud before a press lands is put right by the next pull, as in
\* RevokeDoors), other Macs' own state, a failed write, the upgrade's seeding of the rows (a Rust test has it).
EXTENDS Naturals

CONSTANTS MaxOps,
          Lift   \* when a pull whose list leaves P out gives P back:
                 \* "sole" the code: the trusted owner's row is the only one; "any": its row is among them;
                 \* "pinned": whenever the cloud names the pinned owner; "today": always

Accounts == {"a", "b"}
NoOne == "none"
Here == "here"     \* a pause made on this Mac while no account owned it

VARIABLES owner,   \* whom the cloud names as the Mac's owner
          pin,     \* whom the host trusts (moved only by someone at this Mac)
          row,     \* row[x]: the cloud's revocation row of account x for P
          paused,  \* kith-auth: P reaches nothing
          makers,  \* the host's rows: whose pauses stand here
          due,     \* ghost: pauses applied here that neither their maker undid nor a press here lifted
          ops

vars == <<owner, pin, row, paused, makers, due, ops>>

Init == /\ owner = "a" /\ pin = "a" /\ row = [x \in Accounts |-> FALSE]
        /\ paused = FALSE /\ makers = {} /\ due = {} /\ ops = 0

Op == ops < MaxOps /\ ops' = ops + 1

\* The account is deleted, the Mac leaves it, or another account claims the Mac. The rows stay in the cloud.
OwnerMoves == Op /\ \E o \in (Accounts \cup {NoOne}) \ {owner} : owner' = o
              /\ UNCHANGED <<pin, row, paused, makers, due>>
\* Someone at this Mac confirms the change, or signed the claim.
Confirm == pin # owner /\ pin' = owner /\ UNCHANGED <<owner, row, paused, makers, due, ops>>

PauseElsewhere(x) == Op /\ ~row[x] /\ row' = [row EXCEPT ![x] = TRUE]
                     /\ UNCHANGED <<owner, pin, paused, makers, due>>
UndoElsewhere(x)  == Op /\ row[x] /\ row' = [row EXCEPT ![x] = FALSE] /\ due' = due \ {x}
                     /\ UNCHANGED <<owner, pin, paused, makers>>

\* A press here: through the cloud when it names an owner, on this Mac alone when it names none.
PausePress == Op /\ paused' = TRUE
              /\ LET m == IF owner = NoOne THEN Here ELSE owner
                 IN /\ makers' = makers \cup {m} /\ due' = due \cup {m}
                    /\ row' = [x \in Accounts |-> row[x] \/ x = owner]
              /\ UNCHANGED <<owner, pin>>
UndoPress  == Op /\ paused /\ paused' = FALSE /\ makers' = {} /\ due' = {}
              /\ row' = [x \in Accounts |-> row[x] /\ x # owner]
              /\ UNCHANGED <<owner, pin>>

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
        /\ UNCHANGED <<owner, pin, row, ops>>

Next == OwnerMoves \/ Confirm \/ PausePress \/ UndoPress \/ Pull
        \/ \E x \in Accounts : PauseElsewhere(x) \/ UndoElsewhere(x)

Spec == Init /\ [][Next]_vars /\ WF_vars(Pull)

TypeOK == /\ owner \in Accounts \cup {NoOne} /\ pin \in Accounts \cup {NoOne} /\ row \in [Accounts -> BOOLEAN]
          /\ paused \in BOOLEAN /\ makers \subseteq Accounts \cup {Here} /\ due \subseteq Accounts \cup {Here}
\* A pause ends only by an undo from the account that made it, or by a press at this Mac.
PauseHolds == due # {} => paused
\* And the maker's undo does end it: with the one maker owning the Mac and its row gone, a pull gives P back.
UndoLifts == [](( paused /\ Trusted /\ makers = {owner} /\ ~Listed) =>
                 <>(~paused \/ ~Trusted \/ makers # {owner} \/ Listed))
=============================================================================
