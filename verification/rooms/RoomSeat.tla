---- MODULE RoomSeat ----
\* Rooms with people, the host half of a seat by a room allow (architect 2026-12-03, decisions L2071; the core half is
\* RoomGrants.tla). Who is seated in one room, as the host decides it, in every state the room's agents, the core's grants
\* and allows, the host's own list of allows and its in-memory record of the last live check can reach.
\*
\* The code it stands for:
\*   Live     chat/room_people.rs live_seat / may_run_one: an open stay AND, for an agent in the room now, the core's
\*            standing Given or Allowed (room_access::standing asks people.resolve). Records the Allowed agents it found.
\*   Sync     chat/room_post.rs seat_now (a live event, can't wait on the core): an open stay AND, for an agent in the
\*            room now, the authority's granted OR an agent the last live check found Allowed (room_access::allowed_now).
\*   Allow    room_access::allow: people.roomGrant in the core, then the host list and the record add the agent.
\*   Disallow room_access::disallow: --rm in the core, then the list drops it and the record drops the agent for the room.
\*   Elsewhere a change in the core the host does not make (a grant or --rm by the CLI, a revoke, an undo): the record
\*            is stale until the next live check, which every read, post and myRooms of the person runs.
\* A person's ids and a suspension are as before (RoomsRename.tla, RoomGrants.tla) and not modelled here.
EXTENDS Naturals, FiniteSets

CONSTANTS Agents,
          Mode   \* "code" | "hostlist" (before the fix: any host allow of the person in the room seats her)
                 \* | "nofilter" (the record counts an agent that left the room) | "keepondisallow" (disallow leaves the record)

VARIABLES inroom,   \* the room's agents now
          given,    \* agents given to her (the core's membership rows)
          core,     \* agents the core allows her in this room (people.roomGrant)
          list,     \* the host's list of allows it made (kv room.allows), for listing only
          seen,     \* agents the last live check found Allowed (room_access SEEN)
          stale,    \* the core changed without the host since the last live check
          stay      \* she has an open stay
vars == <<inroom, given, core, list, seen, stale, stay>>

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
                  /\ UNCHANGED <<given, core, list, seen, stale, stay>>
AgentJoins(a) == /\ a \notin inroom /\ inroom' = inroom \cup {a}
                 /\ UNCHANGED <<given, core, list, seen, stale, stay>>
Allow(a) == /\ a \notin core /\ core' = core \cup {a} /\ list' = list \cup {a} /\ seen' = seen \cup {a}
            /\ UNCHANGED <<inroom, given, stale, stay>>
Disallow(a) == /\ a \in core /\ core' = core \ {a} /\ list' = list \ {a}
               /\ seen' = IF Mode = "keepondisallow" THEN seen ELSE seen \ {a}
               /\ UNCHANGED <<inroom, given, stale, stay>>
\* The core alone: a grant, an --rm, a given agent taken or given back. The host's list and record are not told.
Elsewhere == /\ \E c \in SUBSET Agents, g \in SUBSET Agents : core' = c /\ given' = g /\ (c # core \/ g # given)
             /\ stale' = TRUE /\ UNCHANGED <<inroom, list, seen, stay>>
\* A live check: reads the core for every agent of the room now and replaces the record.
Check == /\ seen' = {a \in inroom : a \in core} /\ stale' = FALSE
         /\ UNCHANGED <<inroom, given, core, list, stay>>
Join == ~stay /\ LiveRule /\ stay' = TRUE /\ UNCHANGED <<inroom, given, core, list, seen, stale>>
Leave == stay /\ stay' = FALSE /\ UNCHANGED <<inroom, given, core, list, seen, stale>>

Init == /\ inroom \in SUBSET Agents \ {{}} /\ given \in SUBSET Agents
        /\ core = {} /\ list = {} /\ seen = {} /\ stale = FALSE /\ stay = FALSE

Next == Check \/ Join \/ Leave \/ Elsewhere
        \/ \E a \in Agents : AgentLeaves(a) \/ AgentJoins(a) \/ Allow(a) \/ Disallow(a)
Spec == Init /\ [][Next]_vars

\* --- properties ----------------------------------------------------------------------------------------------------
\* The live check seats her exactly when the core does, for the room's agents now: an allowed agent that left the room
\* seats nobody.
LiveExact == Live = Truth
\* The synchronous check is never wider than the core while nothing changed behind the host's back; a core-only change
\* is caught by the next live check (Check).
SyncNeverWider == ~stale => (Sync => Truth)
\* Positive control: right after a live check, a seat the core gives is not refused by the synchronous check.
SyncNotNarrowerAfterCheck == [][Check => (Truth' => Sync')]_vars
====
