---- MODULE RoomGrants ----
\* Rooms with people: a seated person who was not given the agent (PR #1439, the core half; design review 2026-12-01).
\* What the launch of a room turn is answered with, as a pure function of the authority's facts, checked in every
\* state those facts can reach. The facts: each person's membership row of the agent (fixed per run, chosen at Init),
\* the room grants `room_grants {agent: {room: {person}}}` (one agent, one room here, so a set of people), the agent's
\* group setting `agent_groups` (keep, the default, or drop), revoke and undo, a rename, and who sits in the room.
\*
\* The code it stands for (at cc432094c, with seat's own-turn match fixed in the PR after #1439):
\*   Answer   access/rules/room.rs resolve_room: resolve first (a revoked, held, bot or unknown person keeps its refusal
\*            before any grant row is read); not on the agent + a grant -> allowed as the reader; not on the agent, no
\*            grant -> refused, with room.reader and room.drop for the launch.
\*   Seat     launch/room.rs seat: a row answer is read as is; a refused answer with a room block is: her own turn ->
\*            refused; the owner's turn under keep -> left out of the meet (Skip); else (drop, or another person's turn)
\*            the reader's row.
\*   Nobody   launch/room.rs Asked::Nobody (KITH_ROOM_AUTHOR=*, 2026-12-23, group routines): the author need not be in the
\*            basis, every seat is judged as another person's turn (never her own, never the owner's Skip), and no
\*            person's cap is read (the owner pays; caps are not modelled here).
\*   Launch   launch/room.rs launch_answer + room_grant_in: the author must be in the basis (Nobody excepted); any refusal refuses the
\*            launch; no row left -> owner_basis (acceptEdits, trusted, nothing read beyond the box, no env/jobs/doors);
\*            the meet (rank min, trusted/jobs/doors/beyond AND, env always empty); a Skip clears jobs and doors.
\*   Rooms    authority/rooms.rs: room_grant/--rm, agent_groups; a grant is kept under the first id (first_id), so a
\*            rename moves nothing; a suspension writes no grant row.
\*
\* Ids. The host keys a person's stay, and so KITH_ROOM_MEMBERS and KITH_ROOM_AUTHOR, under their FIRST id (R-rename,
\* Held::first, which a rename never moves); `resolve` answers with the CURRENT id (canonical). The model gives each
\* person one stay id (their name) and a flag `renamed`: after a rename the answer's `person` is no longer the stay id.
\* `Match` is how `seat` decides "this is her own turn": the design matches the person (any id they went by); the code
\* marks the basis entry whose string is the author (her stay id), as the launch's in-basis check compares them. Mode
\* "answerid" is the code before that fix: the answer's `person` compared with the author string.
\*
\* Grant levels, abstracted to the fields the properties read: shape ("room" = a room-shaped answer, "own" = the owner's
\* own answer with their memory and keys), rank (0 default, 1 acceptEdits, 2 the owner's own), trusted, env (a key
\* lent), jobs, doors, beyond (reads or writes past the room's box).
EXTENDS Naturals, FiniteSets

CONSTANTS People,
          Renames,   \* whether a rename may happen (FALSE: the ids never differ)
          Mode       \* "design" | "code" | "answerid" | "grantfirst" | "revokedeletes" | "nograntcheck"
                     \* | "keepowner" | "dropignored" | "keepdoors"
                     \* | "nobodyowner" (a scheduled run launched with the owner as its author)

Owner == "owner"
\* KITH_ROOM_AUTHOR=* (launch/room.rs NOBODY): a scheduled run nobody seated asked for. Never a person's id (launch_answer
\* refuses it among the people), so it is its own author, not in `People`.
Nobody == "*"
Authors == {Owner, Nobody} \cup People

VARIABLES row, inroom, granted, drop, revoked, renamed, snap, dirty
vars == <<row, inroom, granted, drop, revoked, renamed, snap, dirty>>

G(sh, rk, tr, en, jb, dr, by) == [shape |-> sh, rank |-> rk, trusted |-> tr, env |-> en, jobs |-> jb, doors |-> dr, beyond |-> by]
Reader     == G("room", 0, FALSE, FALSE, FALSE, FALSE, FALSE)   \* rules/room.rs reader()
OwnerBasis == G("room", 1, TRUE,  FALSE, FALSE, FALSE, FALSE)   \* launch/room.rs owner_basis()
OwnerOwn   == G("own",  2, TRUE,  TRUE,  TRUE,  TRUE,  TRUE)    \* the owner's own resolve: never in a room
\* A membership row's answer, as a room's meet reads it (env is dropped by the meet in every case).
RowGrant(r) == IF r = "editor" THEN G("room", 1, TRUE, FALSE, TRUE, TRUE, TRUE)
               ELSE G("room", 0, FALSE, FALSE, TRUE, FALSE, TRUE)   \* "guest": default mode, a ticked job, its folders

\* g is no wider than h on every field.
Le(g, h) == /\ g.rank <= h.rank
            /\ (g.trusted => h.trusted) /\ (g.env => h.env) /\ (g.jobs => h.jobs)
            /\ (g.doors => h.doors) /\ (g.beyond => h.beyond)
            /\ (g.shape = "own") => (h.shape = "own")

\* --- resolve --room (access/rules/room.rs) -------------------------------------------------------------------------
\* kind: "refused" (no room block: revoked, held, bot ...), "row" (allowed: a membership row, or the grant's reader),
\* "nonholder" (refused, with room.reader).
Answer(p, Gr) ==
  IF Mode = "grantfirst" /\ row[p] = "none" /\ p \in Gr THEN [kind |-> "row", g |-> Reader]   \* the grant read first
  ELSE IF revoked[p]       THEN [kind |-> "refused",   g |-> Reader]
  ELSE IF row[p] # "none"  THEN [kind |-> "row",       g |-> RowGrant(row[p])]
  ELSE IF p \in Gr         THEN [kind |-> "row",       g |-> Reader]
  ELSE                          [kind |-> "nonholder", g |-> Reader]

\* --- seat (launch/room.rs) --------------------------------------------------------------------------------------------
\* Whether author a is p, as seat decides it. The author string is p's stay id; the answer names p's current id.
Match(p, a) ==
  CASE Mode = "nograntcheck" -> FALSE
    [] Mode = "answerid"     -> a = p /\ ~renamed[p]   \* before the fix: answer.person == KITH_ROOM_AUTHOR
    [] OTHER                 -> a = p   \* the code: the basis entry (her stay id) == KITH_ROOM_AUTHOR

DropOn == drop /\ Mode # "dropignored"

Seat(p, a, Gr) ==
  LET ans == Answer(p, Gr) IN
  CASE ans.kind = "refused" -> [k |-> "refuse", g |-> Reader]
    [] ans.kind = "row"     -> [k |-> "row",    g |-> ans.g]
    [] a \notin {Owner, Nobody} /\ Match(p, a) -> [k |-> "refuse", g |-> Reader]   \* her own turn needs the grant
    [] a = Owner /\ ~DropOn     -> [k |-> "skip",   g |-> Reader]   \* keep: out of the meet, still in the members
    [] OTHER                    -> [k |-> "row",    g |-> Reader]   \* drop, or another person's turn: the reader

Seated == {p \in People : inroom[p]}

Min(S) == CHOOSE x \in S : \A y \in S : x <= y
Meet(S) == G("room", Min({r.rank : r \in S}),
             \A r \in S : r.trusted, FALSE, \A r \in S : r.jobs, \A r \in S : r.doors, \A r \in S : r.beyond)

Refused == [ok |-> FALSE, g |-> Reader]

\* The launch of a turn of the room started by a (Owner, or a person by their stay id), with grants Gr.
LaunchG(a0, Gr) ==
  LET a == IF Mode = "nobodyowner" /\ a0 = Nobody THEN Owner ELSE a0 IN   \* nobodyowner: the author left unset, so Kai
  IF Seated = {} \/ (a \notin {Owner, Nobody} /\ a \notin Seated) THEN Refused   \* no basis / the author is not in the room
  ELSE LET seats == {Seat(p, a, Gr) : p \in Seated}
           rows  == {s.g : s \in {x \in seats : x.k = "row"}}
           skip  == \E s \in seats : s.k = "skip"
       IN IF \E s \in seats : s.k = "refuse" THEN Refused
          ELSE IF rows = {} /\ Mode = "keepowner" THEN [ok |-> TRUE, g |-> OwnerOwn]
          ELSE LET m == Meet(IF rows = {} THEN {OwnerBasis} ELSE rows)
               IN [ok |-> TRUE,
                   g  |-> IF skip /\ Mode # "keepdoors" THEN [m EXCEPT !.jobs = FALSE, !.doors = FALSE] ELSE m]

Launch(a) == LaunchG(a, granted)
Launches == [a \in Authors |-> Launch(a)]

\* A seated person the agent was not shared with (row none) who is not cut off.
NonHolder(p) == inroom[p] /\ row[p] = "none" /\ ~revoked[p]

\* --- the facts change ----------------------------------------------------------------------------------------------
Revoked == {p \in People : revoked[p]}
\* Every change but a revoke or undo marks the snapshot stale while someone is revoked: undo restores exactly what a
\* revoke took only when nothing else moved in between.
Touch == dirty' = (dirty \/ Revoked # {})

Join(p) == /\ ~inroom[p] /\ ~revoked[p] /\ inroom' = [inroom EXCEPT ![p] = TRUE]
           /\ Touch /\ UNCHANGED <<row, granted, drop, revoked, renamed, snap>>
Leave(p) == /\ inroom[p] /\ inroom' = [inroom EXCEPT ![p] = FALSE]
            /\ Touch /\ UNCHANGED <<row, granted, drop, revoked, renamed, snap>>
\* people.roomGrant (and --rm): owner-only, idempotent; the owner and bots are refused (not modelled: no such People).
Grant(p) == /\ p \notin granted /\ granted' = granted \cup {p}
            /\ Touch /\ UNCHANGED <<row, inroom, drop, revoked, renamed, snap>>
Ungrant(p) == /\ p \in granted /\ granted' = granted \ {p}
              /\ Touch /\ UNCHANGED <<row, inroom, drop, revoked, renamed, snap>>
\* people.agentGroups keep|drop.
SetDrop(v) == /\ drop # v /\ drop' = v
              /\ Touch /\ UNCHANGED <<row, inroom, granted, revoked, renamed, snap>>
\* A rename: the grant and the stay are both kept under the first id, so neither moves.
Rename(p) == /\ Renames /\ ~renamed[p] /\ renamed' = [renamed EXCEPT ![p] = TRUE]
             /\ Touch /\ UNCHANGED <<row, inroom, granted, drop, revoked, snap>>
\* A suspension is one fact on the person: no grant row is touched (revokedeletes: the grant is dropped with it).
\* One person revoked at a time, so the snapshot is theirs.
Revoke(p) == /\ Revoked = {} /\ revoked' = [revoked EXCEPT ![p] = TRUE]
             /\ granted' = IF Mode = "revokedeletes" THEN granted \ {p} ELSE granted
             /\ snap' = Launches /\ dirty' = FALSE
             /\ UNCHANGED <<row, inroom, drop, renamed>>
Undo(p) == /\ revoked[p] /\ revoked' = [revoked EXCEPT ![p] = FALSE]
           /\ UNCHANGED <<row, inroom, granted, drop, renamed, snap, dirty>>

Init == /\ row \in [People -> {"none", "guest", "editor"}]
        /\ inroom = [p \in People |-> FALSE] /\ granted = {} /\ drop \in BOOLEAN
        /\ revoked = [p \in People |-> FALSE] /\ renamed = [p \in People |-> FALSE]
        /\ snap = [a \in Authors |-> Refused] /\ dirty = TRUE

Next == \E p \in People : Join(p) \/ Leave(p) \/ Grant(p) \/ Ungrant(p) \/ Rename(p) \/ Revoke(p) \/ Undo(p)
        \/ \E v \in BOOLEAN : SetDrop(v)
Spec == Init /\ [][Next]_vars

\* --- properties ----------------------------------------------------------------------------------------------------
\* Her own turn needs the grant (or a row of her own), and a turn of hers without a row is the reader's at most.
HerTurnNeedsGrant == \A p \in People :
  inroom[p] /\ Launch(p).ok => /\ ~revoked[p] /\ (row[p] # "none" \/ p \in granted)
                               /\ (row[p] = "none" => Le(Launch(p).g, Reader))
\* A revoked person in the room refuses every turn of it, whoever started it (refused before any grant row).
RevokeRefuses == \A a \in Authors : (Revoked \cap Seated # {}) => ~Launch(a).ok
\* A revoke writes no grant, row, setting or seat.
RevokeWritesNoRow == [][(\E p \in People : ~revoked[p] /\ revoked'[p]) => UNCHANGED <<row, granted, drop, inroom>>]_vars
\* Undo gives back exactly the answers the revoke took, when nothing else changed meanwhile.
UndoRestores == [][(\E p \in People : revoked[p] /\ ~revoked'[p]) /\ ~dirty => Launches' = snap]_vars
\* A rename changes no answer.
RenameKeepsAnswers == [][(\E p \in People : ~renamed[p] /\ renamed'[p]) => Launches' = Launches]_vars
\* Keep never gives the owner's own answer: every launch is room shaped, lends no key, never a free shell above
\* acceptEdits; with someone seated who lacks the agent no job or door is listed.
KeepRoomShaped == \A a \in Authors : Launch(a).ok =>
  /\ Launch(a).g.shape = "room" /\ ~Launch(a).g.env /\ Launch(a).g.rank <= 1
  /\ ((\E p \in People : NonHolder(p)) => ~Launch(a).g.jobs /\ ~Launch(a).g.doors)
\* Drop narrows the owner's turn to the reader while anyone seated lacks the agent.
DropNarrows == (drop /\ \E p \in People : NonHolder(p)) => (Launch(Owner).ok => Le(Launch(Owner).g, Reader))
\* A turn another person started narrows by the non-holder's reader row, keep or drop.
PersonTurnNarrows == \A a \in People : ((\E p \in People \ {a} : NonHolder(p)) /\ Launch(a).ok) => Le(Launch(a).g, Reader)
\* A run nobody seated asked for is never wider than a seated person's own turn, and with someone seated who lacks the agent
\* it is the reader's at most (never skipped the way the owner's turn under keep skips them).
NobodyNarrows == (Launch(Nobody).ok /\ Seated # {}) =>
  /\ \A p \in Seated : Launch(p).ok => Le(Launch(Nobody).g, Launch(p).g)
  /\ ((\E q \in People : NonHolder(q)) => Le(Launch(Nobody).g, Reader))
\* Positive control: keep with only ungranted non-holders seated runs the owner's turn at the owner's room level.
KeepRuns == (~drop /\ Seated # {} /\ \A p \in Seated : NonHolder(p) /\ p \notin granted)
              => Launch(Owner).ok /\ Launch(Owner).g = OwnerBasis
\* A question, not a rule: under keep, does giving a non-holder the agent in the room narrow the owner's turns? (The code:
\* yes, a granted person is a row of the meet, the reader's.)
GrantKeepsOwnerLevel == ~drop => \A p \in granted : NonHolder(p) => Launch(Owner) = LaunchG(Owner, granted \ {p})
====
