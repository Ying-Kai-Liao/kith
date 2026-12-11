---- MODULE RoomSeat ----
\* Rooms with people, the host half of a seat by a room allow (architect 2026-12-03, decisions L2071; the core half is
\* RoomGrants.tla). Who is seated in one room, as the host decides it, in every state the room's agents, the core's grants
\* and allows, the host's own list of allows and its in-memory record of the last live check can reach.
\*
\* The code it stands for:
\*   Live     chat/room_people.rs live_seat / may_run_one: an open stay AND, for an agent in the room now, the core's
\*            standing Given or Allowed (room_access::standing asks people.resolve). Two steps, since the core calls take
\*            time: CheckRead takes the room's epoch (room_access::epoch) and reads the core; CheckWrite records the
\*            Allowed agents it found (room_access::note_allowed), only if the epoch has not moved since (`bumped`).
\*   Sync     chat/room_post.rs seat_now (a live event, can't wait on the core): an open stay AND, for an agent in the
\*            room now, the authority's granted OR an agent the last live check found Allowed (room_access::allowed_now).
\*   Allow    room_access::allow, two steps like a live check: AllowCall takes the room's epoch and has the core grant
\*            (people.roomGrant); AllowWrite adds the agent to the record only if the epoch has not moved since
\*            (`abumped`), and to the host list either way (it only lists).
\*   Disallow room_access::disallow: --rm in the core, then the list drops it, the record drops the agent for the room and
\*            the room's epoch moves (forget_person moves it too; a person's ids are not modelled).
\*   Elsewhere a change in the core the host does not make (a grant or --rm by the CLI, a revoke, an undo): the record
\*            is stale until the next live check, which every read, post and myRooms of the person runs.
\* A person's ids and a suspension are as before (RoomsRename.tla, RoomGrants.tla) and not modelled here. One live check
\* is in flight at a time: each one in the code takes its own epoch, so two only race as each does with a Disallow.
EXTENDS Naturals, FiniteSets

CONSTANTS Agents,
          Mode   \* "code" | "hostlist" (before the fix: any host allow of the person in the room seats her)
                 \* | "nofilter" (the record counts an agent that left the room) | "keepondisallow" (disallow leaves the record)
                 \* | "noepoch" (the write ignores the epoch: a check in flight writes a take-back's allow back)
                 \* | "allownoepoch" (the allow's record write ignores the epoch: an allow whose core answer comes back
                 \*   after a take-back of the same agent writes her back; architect 12-10 daily review, S1)

VARIABLES inroom,   \* the room's agents now
          given,    \* agents given to her (the core's membership rows)
          core,     \* agents the core allows her in this room (people.roomGrant)
          list,     \* the host's list of allows it made (kv room.allows), for listing only
          seen,     \* agents the last live check found Allowed (room_access SEEN)
          stale,    \* the core changed without the host since the last live check
          stay,     \* she has an open stay
          inflight, \* a live check has read the core and not yet written
          found,    \* what that check found Allowed
          rstale,   \* the core changed without the host since that check read it
          bumped,   \* the room's epoch moved since that check took it
          snap,     \* <<inroom, given, core>> when that check read (for the positive control only)
          allowing, \* the agent of an allow whose core call is done and whose record write is not ({} or one agent)
          abumped,  \* the room's epoch moved since that allow took it
          astale    \* the core changed without the host since that allow's grant
check == <<inflight, found, rstale, bumped, snap, allowing, abumped, astale>>
vars == <<inroom, given, core, list, seen, stale, stay, inflight, found, rstale, bumped, snap, allowing, abumped, astale>>

\* The seat the core's facts say she has: an agent of the room now, given or allowed in this room.
Has == \E a \in inroom : a \in given \/ a \in core
Truth == stay /\ Has

\* The live check's rule, stay aside (a join asks it too: add_person_for).
LiveRule == IF Mode = "hostlist" THEN (\E a \in inroom : a \in given) \/ list # {} ELSE Has
Live == stay /\ LiveRule

Sync == stay /\ \E a \in (IF Mode = "nofilter" THEN Agents ELSE inroom) : a \in given \/ a \in seen

\* --- the facts change ----------------------------------------------------------------------------------------------
\* The owner edits the room's members (a room keeps at least one agent).
AgentLeaves(a) == /\ a \in inroom /\ Cardinality(inroom) > 1 /\ inroom' = inroom \ {a}
                  /\ UNCHANGED <<given, core, list, seen, stale, stay>> /\ UNCHANGED check
AgentJoins(a) == /\ a \notin inroom /\ inroom' = inroom \cup {a}
                 /\ UNCHANGED <<given, core, list, seen, stale, stay>> /\ UNCHANGED check
\* The write tells what the core said at the grant, so a core-only change since then (a CLI --rm) leaves the record
\* stale like a live check's read does, even when a live check read the change in between.
\* One allow in flight at a time: each takes its own epoch, so two only race as each does with a Disallow.
AllowCall(a) == /\ allowing = {} /\ a \notin core /\ core' = core \cup {a}
                /\ allowing' = {a} /\ abumped' = FALSE /\ astale' = FALSE
                /\ UNCHANGED <<inroom, given, list, seen, stale, stay, inflight, found, rstale, bumped, snap>>
AllowWritten == Mode = "allownoepoch" \/ ~abumped
AllowWrite == /\ allowing # {} /\ allowing' = {}
              /\ list' = list \cup allowing
              /\ IF AllowWritten THEN seen' = seen \cup allowing /\ stale' = (stale \/ astale)
                                  ELSE UNCHANGED <<seen, stale>>
              /\ UNCHANGED <<inroom, given, core, stay, inflight, found, rstale, bumped, snap, abumped, astale>>
Disallow(a) == /\ a \in core /\ core' = core \ {a} /\ list' = list \ {a}
               /\ seen' = IF Mode = "keepondisallow" THEN seen ELSE seen \ {a}
               /\ bumped' = TRUE /\ abumped' = TRUE
               /\ UNCHANGED <<inroom, given, stale, stay, inflight, found, rstale, snap, allowing, astale>>
\* The core alone: a grant, an --rm, a given agent taken or given back. The host's list and record are not told.
Elsewhere == /\ \E c \in SUBSET Agents, g \in SUBSET Agents : core' = c /\ given' = g /\ (c # core \/ g # given)
             /\ stale' = TRUE /\ rstale' = TRUE /\ astale' = TRUE
             /\ UNCHANGED <<inroom, list, seen, stay, inflight, found, bumped, snap, allowing, abumped>>
\* A live check, read half: takes the epoch, then reads the core for every agent of the room now.
CheckRead == /\ ~inflight /\ inflight' = TRUE /\ found' = {a \in inroom : a \in core}
             /\ rstale' = FALSE /\ bumped' = FALSE /\ snap' = <<inroom, given, core>>
             /\ UNCHANGED <<inroom, given, core, list, seen, stale, stay, allowing, abumped, astale>>
\* Write half: replaces the record with what it read, unless the epoch moved (then the write is dropped: fails closed).
Written == Mode = "noepoch" \/ ~bumped
CheckWrite == /\ inflight /\ inflight' = FALSE
              /\ IF Written THEN seen' = found /\ stale' = rstale ELSE UNCHANGED <<seen, stale>>
              /\ UNCHANGED <<inroom, given, core, list, stay, found, rstale, bumped, snap, allowing, abumped, astale>>
Join == ~stay /\ LiveRule /\ stay' = TRUE /\ UNCHANGED <<inroom, given, core, list, seen, stale>> /\ UNCHANGED check
Leave == stay /\ stay' = FALSE /\ UNCHANGED <<inroom, given, core, list, seen, stale>> /\ UNCHANGED check

Init == /\ inroom \in SUBSET Agents \ {{}} /\ given \in SUBSET Agents
        /\ core = {} /\ list = {} /\ seen = {} /\ stale = FALSE /\ stay = FALSE
        /\ inflight = FALSE /\ found = {} /\ rstale = FALSE /\ bumped = FALSE /\ snap = <<{}, {}, {}>>
        /\ allowing = {} /\ abumped = FALSE /\ astale = FALSE

Next == CheckRead \/ CheckWrite \/ AllowWrite \/ Join \/ Leave \/ Elsewhere
        \/ \E a \in Agents : AgentLeaves(a) \/ AgentJoins(a) \/ AllowCall(a) \/ Disallow(a)
Spec == Init /\ [][Next]_vars

\* --- properties ----------------------------------------------------------------------------------------------------
\* The live check seats her exactly when the core does, for the room's agents now: an allowed agent that left the room
\* seats nobody.
LiveExact == Live = Truth
\* The synchronous check is never wider than the core while nothing changed behind the host's back; a core-only change
\* is caught by the next live check that reads after it.
SyncNeverWider == ~stale => (Sync => Truth)
\* Positive control: right after a live check that nothing changed under and whose write landed, a seat the core gives is
\* not refused by the synchronous check. (A write dropped for a moved epoch leaves the record narrower until the next
\* live check: fails closed.)
SyncNotNarrowerAfterCheck == [][CheckWrite /\ Written /\ snap = <<inroom, given, core>> => (Truth' => Sync')]_vars
====
