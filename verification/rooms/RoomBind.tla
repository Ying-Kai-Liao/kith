---------------------------- MODULE RoomBind ----------------------------
(***************************************************************************)
(* Which Claude session a room's turn prompts, and who decides. One agent  *)
(* in one room; a join starts a new epoch, and an epoch has one            *)
(* conversation in the core (R-g). The host's room actor names the session *)
(* it loaded; the core's conversation names the session it is bound to     *)
(* (engine_sessions: conversation, account -> session).                    *)
(*                                                                         *)
(* The code today (CoreOwnsBinding = FALSE): the host names the            *)
(* conversation by the session it loaded (writer_turn.rs, OwnedTurn:       *)
(* conversation = sid). The core makes the epoch's conversation on the     *)
(* first claim (basis.rs create_room_conversation, then claim_next's       *)
(* transcripts::rows::start, which keeps a row that is there and ignores   *)
(* the session offered). A turn whose load ended on another session than   *)
(* the epoch's conversation gives its claim up and begins again on that    *)
(* session (reload_under_claim, PR 2001): the core refuses it as a second  *)
(* conversation of the epoch, on every turn after.                         *)
(*                                                                         *)
(* The design (CoreOwnsBinding = TRUE, room-turn-design 2026-12-13, step   *)
(* 3): hostclaim.ensure returns the epoch's existing conversation;         *)
(* hostclaim.turn carries the session to prompt and `rebind`; the core     *)
(* binds an unbound conversation, refuses a conversation bound to another  *)
(* session with `have`, and rebinds only to a session no conversation      *)
(* holds. `rebind` is the host's word: the core cannot tell why a host     *)
(* sends it (a pulled schedule always does), so the model's host sends it  *)
(* on any turn and the core's own check is what keeps RG2.                 *)
(*                                                                         *)
(* Built in step 3b (core only): the core serves both. A host that sends   *)
(* no `rebind` is an older host and gets the path above (BeginToday:       *)
(* rows::start, Bind::Keep); a host that sends it, true or false, gets     *)
(* the design (BeginDesign: rows::bind, Bind::Strict). The refusal that    *)
(* names no `have` is the `mixed` branch: the session is another           *)
(* conversation's and the conversation has none, so the host makes its     *)
(* own. The model has one account per conversation; the code holds a      *)
(* session as taken when any other (conversation, account) row has it.     *)
(*                                                                         *)
(* Built in step 3c (the host): a room actor asks ensure once per epoch    *)
(* and keeps the id (hc; a join or a host restart asks again), queues and  *)
(* claims on it, and sends `rebind` on every claim (BeginDesign). The      *)
(* model's host may rebind on any turn; the code's is a subset: it sends   *)
(* false first, so the core's `have` (hs' = b) sends it to the             *)
(* conversation's own session, and true only for a session the process     *)
(* made itself (pm) after `have` could not be loaded or after a load under *)
(* the claim ended on a fresh one (Reload, then Prompt's gaveup), and for  *)
(* a pulled schedule's fire. A turn named by its session (no room, no      *)
(* schedule) is outside this model: its conversation is the session's own  *)
(* name, a refusal gives the turn up and the next is a new conversation.   *)
(*                                                                         *)
(* Built in the second core PR (2026-12-24): a rebind names the session it  *)
(* replaces, and a wake never takes the conversation's row. The host's     *)
(* belief about the row is `seen` (what `have` told it, or what it bound): *)
(* `hostclaim.turn` carries it as `replaces` and the core binds in the     *)
(* claim's transaction only if the row still holds it (Replaces = TRUE).   *)
(* Two lanes of one room share the conversation across two host actors:    *)
(* OtherLane is the other one binding a session of its own between this    *)
(* host's read and its claim. A bare rebind (Replaces = FALSE) overwrites  *)
(* it (LOST, RG5); the compare refuses it with `have`. A wake turn         *)
(* (Wake) prompts a session its own queue made and, in the core, binds     *)
(* nothing (WakeBinds = FALSE): the wake that inserted the row (TRUE) made *)
(* the next ordinary message load the wake's session (RG6). The rows an    *)
(* old wake wrote (conversation `acp:...`) are outside the model: the code *)
(* ignores them in held_elsewhere, and the model has no such conversation. *)
(*                                                                         *)
(* A step in the code is one action; a check followed later by what it     *)
(* guards is two. Ids are one pool: a conversation id and a session id are *)
(* both ids the host or the engine makes (the host names a conversation by *)
(* its first session today). The core refuses a new conversation named by  *)
(* another conversation's session (rows::refuse_session_name, ensure and   *)
(* enqueue with `bind`, which the host that sends `rebind` sends too): the *)
(* pool encodes it, a new conversation takes an id that is not used. An    *)
(* older host sends no `bind` and is not refused; its room conversation is *)
(* named by the session it is bound to (BeginToday), so it never names     *)
(* another's.                                                              *)
(*                                                                         *)
(* RG1 one conversation per epoch.  RG2 a session is bound to at most one  *)
(* conversation.  RG3 a room turn prompts the session its own epoch's      *)
(* conversation is bound to.  RG4 no wedge: a turn that is wanted is       *)
(* eventually prompted, after a failed load too (Progress, a temporal      *)
(* property under weak fairness of the host's steps).                      *)
(*                                                                         *)
(* Code (covered files and SYNC: verification/rooms/drift.sh):            *)
(*   W = serve/host/src/agent/bot/writer_turn.rs (writer_claim,            *)
(*       epoch_conversation, follow_core, reload_under_claim,              *)
(*       begin_again), terminal/core_writer.rs (ensure_room, attempt,      *)
(*       claim_turn, not_claimed: Begin::Have)                             *)
(*   B = core/runtime/src/conversations/basis.rs (check_target,            *)
(*       create_room_conversation, ensure_room)                            *)
(*   H = core/runtime/src/hostclaim.rs (ensure, turn, enqueue)            *)
(*   F = core/runtime/src/accounts/failover.rs (claim_next)                *)
(*   R = core/runtime/src/transcripts/rows.rs (start, bind, held_elsewhere)*)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    NIds,                \* ids the host and the engine can make: 1..NIds
    MaxEpochs,           \* join epochs
    MaxTurns,            \* room posts that want a turn
    MaxFails,            \* turns that end after the claim and before the prompt (a stop, a dead process)
    MaxRestarts,         \* host restarts: the process forgets what it loaded and what it made
    MaxLoses,            \* the room lane's session is lost (the kv entry removed): the next turn starts a session
    \* --- the code today or the design
    CoreOwnsBinding,     \* FALSE: today (the host names the conversation by its session). TRUE: the design (ensure, `have`, rebind)
    EnsureReturnsEpoch,  \* design: hostclaim.ensure with a room returns the epoch's conversation, whatever id the host offers
    CanRebind,           \* design: a turn that sends `rebind` may move its conversation to another session
    BindAnywhere,        \* BROKEN: an unbound conversation takes a session another conversation holds
    RebindAnywhere,      \* BROKEN: a rebind takes a session another conversation holds
    PromptFollowsClaim,  \* TRUE since PR 2001: a load that ends on another session gives the claim up. FALSE (before it): prompt it
    SecondConversation,  \* BROKEN: the core makes a second conversation for an epoch (R-g refusal dropped)
    Replaces,            \* TRUE: a rebind carries `replaces`, the session the host believes the row holds, and the core compares
                         \* it in the claim's transaction. FALSE (BROKEN): a bare rebind overwrites whatever is bound
    WakeBinds,           \* BROKEN: a wake turn inserts the conversation's row with the session its queue named
    MaxOthers,           \* the other lane binds a session of its own to the conversation (two host actors, one conversation)
    MaxWakes,            \* wake turns
    FreshAtJoin          \* TRUE: a join starts the room on a new session (the code: room_turn.rs, the room person's id carries
                         \* the join gen). FALSE: the lane keeps the old epoch's session, a stale lane the design must refuse

Ids == 1..NIds

VARIABLES
    ep,        \* the join epoch now
    ce,        \* core: per id, the epoch of the room conversation with that id (0: no such conversation)
    bound,     \* core: per conversation id, the session it is bound to (0: none yet)
    tx,        \* per session id: it has a transcript (a prompt reached it); a session without one cannot be loaded again
    used,      \* ids made so far (conversations and sessions)
    pm,        \* sessions this process made (loaded in it: a restart forgets them)
    hs,        \* host: the session of the room's lane (0: none), what the next turn loads
    hc,        \* host: the epoch's conversation as hostclaim.ensure returned it (0: not asked since the process started)
    seen,      \* host: the session the host believes the conversation is bound to (0: it has not been told)
    wk,        \* sessions a wake turn prompted
    wakes, others,
    ph,        \* the turn: "idle" "claimed" (hostclaim.turn gave a claim) "ready" (the session is loaded under the claim)
    cs,        \* the session the claim names (its lock key)
    cc,        \* the conversation the claim is on
    want,      \* a room post waits for its turn
    turns, fails, restarts, losses,
    viol,      \* RG3 tag
    ev         \* events that happened (for the reachability probes)

aux == <<seen, wk, wakes, others>>
vars == <<ep, ce, bound, tx, used, pm, hs, hc, seen, wk, wakes, others, ph, cs, cc, want, turns, fails, restarts, losses, viol, ev>>

Holds(s) == {c \in Ids : bound[c] = s}
HeldElsewhere(c, s) == \E o \in Ids : o /= c /\ bound[o] = s
EpochConv == {c \in Ids : ce[c] = ep}
Loadable(s) == s \in pm \/ tx[s]

TypeOK ==
    /\ ep \in 1..MaxEpochs /\ ce \in [Ids -> 0..MaxEpochs] /\ bound \in [Ids -> 0..NIds]
    /\ tx \in [Ids -> BOOLEAN] /\ used \subseteq Ids /\ pm \subseteq used
    /\ hs \in 0..NIds /\ hc \in 0..NIds /\ ph \in {"idle", "claimed", "ready"}
    /\ cs \in 0..NIds /\ cc \in 0..NIds /\ want \in 0..1
    /\ seen \in 0..NIds /\ wk \subseteq used /\ wakes \in 0..MaxWakes /\ others \in 0..MaxOthers
    /\ viol \subseteq {"RG3", "LOST"}
    /\ ev \subseteq {"rebound", "have", "gaveup", "prompted", "epoch2", "second", "refused", "mixed", "other", "wake", "stale"}

Init ==
    /\ ep = 1 /\ ce = [c \in Ids |-> 0] /\ bound = [c \in Ids |-> 0] /\ tx = [s \in Ids |-> FALSE]
    /\ used = {} /\ pm = {} /\ hs = 0 /\ hc = 0 /\ seen = 0 /\ wk = {} /\ wakes = 0 /\ others = 0 /\ ph = "idle" /\ cs = 0 /\ cc = 0 /\ want = 0
    /\ turns = 0 /\ fails = 0 /\ restarts = 0 /\ losses = 0 /\ viol = {} /\ ev = {}

\* A room post wants a turn.
Post ==
    /\ want = 0 /\ turns < MaxTurns /\ ph = "idle"
    /\ want' = 1 /\ turns' = turns + 1
    /\ UNCHANGED <<ep, ce, bound, tx, used, pm, hs, hc, ph, cs, cc, fails, restarts, losses, viol, ev>>
    /\ UNCHANGED aux

\* A person joins: a new epoch. The host's conversation is asked for again. FreshAtJoin = FALSE: its lane still holds the
\* last epoch's session (a stale lane the core must not let the new epoch take).
Join ==
    /\ want = 0 /\ ph = "idle" /\ ep < MaxEpochs
    /\ ep' = ep + 1 /\ hc' = 0 /\ seen' = 0 /\ hs' = (IF FreshAtJoin THEN 0 ELSE hs)
    /\ UNCHANGED <<wk, wakes, others>>
    /\ UNCHANGED <<ce, bound, tx, used, pm, ph, cs, cc, want, turns, fails, restarts, losses, viol, ev>>

\* The host restarts: the process has loaded and made nothing, the actor has asked for no conversation. The lane's session
\* (kv) is still there.
Restart ==
    /\ restarts < MaxRestarts /\ ph = "idle"
    /\ restarts' = restarts + 1 /\ pm' = {} /\ hc' = 0 /\ seen' = 0
    /\ UNCHANGED <<wk, wakes, others>>
    /\ UNCHANGED <<ep, ce, bound, tx, used, hs, ph, cs, cc, want, turns, fails, losses, viol, ev>>

\* The lane's session is gone from the host's store (a lane reset) or replaced by one made before (an old lane's, another
\* lane's): the next turn starts a session or offers that one, whatever the core has bound.
LoseLane ==
    /\ want = 1 /\ ph = "idle" /\ hs /= 0 /\ losses < MaxLoses
    /\ losses' = losses + 1 /\ hs' \in ({0} \cup (used \ wk)) \ {hs}   \* never a wake's: that session is its queue's own
    /\ UNCHANGED <<ep, ce, bound, tx, used, pm, hc, ph, cs, cc, want, turns, fails, restarts, viol, ev>>
    /\ UNCHANGED aux

\* writer_claim ... sync_warm / ensure_session: a lane with no session starts one (a session no turn has prompted has no
\* transcript).
Prepare ==
    /\ want = 1 /\ ph = "idle" /\ hs = 0
    /\ \E f \in Ids \ used : hs' = f /\ used' = used \cup {f} /\ pm' = pm \cup {f}
    /\ UNCHANGED <<ep, ce, bound, tx, hc, ph, cs, cc, want, turns, fails, restarts, losses, viol, ev>>
    /\ UNCHANGED aux

\* H ensure with a room (design only): the conversation of (agent, room, epoch). Whatever id the host offers, the core
\* answers the epoch's own when it has one (EnsureReturnsEpoch); FALSE: a second id for the epoch is refused (ensure_room).
Ensure ==
    /\ CoreOwnsBinding /\ want = 1 /\ ph = "idle" /\ hc = 0
    /\ IF EpochConv /= {}
       THEN IF EnsureReturnsEpoch
            THEN hc' = (CHOOSE c \in EpochConv : TRUE) /\ UNCHANGED <<ce, used, ev>>
            ELSE UNCHANGED <<hc, ce, used>> /\ ev' = ev \cup {"refused"}
       ELSE \E n \in Ids \ used :
              /\ ce' = [ce EXCEPT ![n] = ep] /\ used' = used \cup {n} /\ hc' = n /\ UNCHANGED ev
    /\ UNCHANGED <<ep, bound, tx, pm, hs, ph, cs, cc, want, turns, fails, restarts, losses, viol>>
    /\ UNCHANGED aux

\* W attempt / claim_turn -> H turn -> F claim_next: the claim and, with it, the conversation's session row.
\* Today: the conversation is named by the session, the core creates it for the epoch on the first claim (R-g: not when the
\* epoch has one, nor when the id is another epoch's) and `rows::start` keeps the row it finds (bound is set once).
BeginToday ==
    /\ ~CoreOwnsBinding /\ want = 1 /\ ph = "idle" /\ hs /= 0
    /\ LET c == hs IN
       IF ce[c] = ep
       THEN /\ ph' = "claimed" /\ cs' = bound[c] /\ cc' = c /\ UNCHANGED <<ce, bound, used, ev>>
       ELSE IF ce[c] = 0 /\ (EpochConv = {} \/ SecondConversation)
       THEN /\ ce' = [ce EXCEPT ![c] = ep] /\ bound' = [bound EXCEPT ![c] = hs]
            /\ ph' = "claimed" /\ cs' = hs /\ cc' = c /\ used' = used \cup {c}
            /\ ev' = IF EpochConv /= {} THEN ev \cup {"second"} ELSE ev
       ELSE UNCHANGED <<ce, bound, ph, cs, cc, used>> /\ ev' = ev \cup {"refused"}   \* R-g: the turn fails, the post waits
    /\ UNCHANGED <<ep, tx, pm, hs, hc, want, turns, fails, restarts, losses, viol>>
    /\ UNCHANGED aux

\* The design's claim: conversation hc, session hs, and `rebind`, which the host may send on any turn (a pulled schedule
\* always does; a room actor when it could not load the session a claim named and made hs instead). The core takes only
\* the host's word for it, so the model's host always sends it. The bind runs in the claim's transaction: an unbound
\* conversation takes the session, the session it has is the claim, another gets a refusal that names it (`have`) unless
\* the turn rebinds, and a bind or rebind needs a session no conversation holds.
BeginDesign ==
    /\ CoreOwnsBinding /\ want = 1 /\ ph = "idle" /\ hs /= 0 /\ hc /= 0
    /\ LET c == hc
           s == hs
           b == bound[c]
           free == ~HeldElsewhere(c, s)
       IN IF b = s
          THEN /\ ph' = "claimed" /\ cs' = s /\ cc' = c /\ seen' = s /\ UNCHANGED <<bound, hs, ev, viol>>
          ELSE IF b = 0
          THEN IF BindAnywhere \/ free
               THEN /\ bound' = [bound EXCEPT ![c] = s] /\ ph' = "claimed" /\ cs' = s /\ cc' = c /\ seen' = s
                    /\ UNCHANGED <<hs, ev, viol>>
               ELSE \* the session is another conversation's: refused, the host makes its own
                    /\ hs' = 0 /\ ev' = ev \cup {"mixed"} /\ UNCHANGED <<bound, ph, cs, cc, seen, viol>>
          ELSE IF CanRebind /\ (RebindAnywhere \/ free) /\ (~Replaces \/ b = seen)
               THEN \* LOST: the binding overwritten is not the one the host last saw (a bare rebind took another lane's)
                    /\ bound' = [bound EXCEPT ![c] = s] /\ ph' = "claimed" /\ cs' = s /\ cc' = c /\ seen' = s
                    /\ ev' = ev \cup {"rebound"} /\ viol' = IF b = seen THEN viol ELSE viol \cup {"LOST"}
                    /\ UNCHANGED hs
               ELSE \* refused with `have`: the host loads the conversation's session. A compare that failed (`replaces` is not
                    \* what the row holds) is the same refusal.
                    /\ hs' = b /\ seen' = b /\ UNCHANGED <<bound, ph, cs, cc, viol>>
                    /\ ev' = ev \cup {"have"} \cup (IF CanRebind /\ free /\ seen /= 0 /\ b /= seen THEN {"stale"} ELSE {})
    /\ UNCHANGED <<ep, ce, tx, used, pm, hc, want, turns, fails, restarts, losses, wk, wakes, others>>

\* The other lane of the room (a second host actor on the same conversation) binds a session of its own that it has prompted,
\* between this host's read of the row and its claim. Whatever was bound (or nothing) is replaced.
OtherLane ==
    /\ CoreOwnsBinding /\ others < MaxOthers /\ want = 1 /\ ph = "idle" /\ hc /= 0
    /\ \E f \in Ids \ used :
         /\ bound' = [bound EXCEPT ![hc] = f] /\ used' = used \cup {f} /\ tx' = [tx EXCEPT ![f] = TRUE]
    /\ others' = others + 1 /\ ev' = ev \cup {"other"}
    /\ UNCHANGED <<ep, ce, pm, hs, hc, seen, wk, wakes, ph, cs, cc, want, turns, fails, restarts, losses, viol>>

\* A wake turn on the conversation: it prompts the session the wake queue made and answers the claim with it. The core binds
\* nothing for it (claim_next: the turn's stored source is `wake`). WakeBinds (BROKEN, before): its insert took the row.
Wake ==
    /\ CoreOwnsBinding /\ wakes < MaxWakes /\ ph = "idle" /\ hc /= 0
    /\ \E w \in Ids \ used :
         /\ used' = used \cup {w} /\ wk' = wk \cup {w} /\ tx' = [tx EXCEPT ![w] = TRUE]
         /\ bound' = IF WakeBinds /\ bound[hc] = 0 THEN [bound EXCEPT ![hc] = w] ELSE bound
    /\ wakes' = wakes + 1 /\ ev' = ev \cup {"wake"}
    /\ UNCHANGED <<ep, ce, pm, hs, hc, seen, others, ph, cs, cc, want, turns, fails, restarts, losses, viol>>

\* W writer_step7 / reload_under_claim: the session loads again under the claim. A session that cannot be loaded (no
\* transcript, not made by this process) starts another.
Reload ==
    /\ ph = "claimed"
    /\ IF Loadable(hs)
       THEN UNCHANGED <<hs, used, pm>>
       ELSE \E f \in Ids \ used : hs' = f /\ used' = used \cup {f} /\ pm' = pm \cup {f}
    /\ ph' = "ready"
    /\ UNCHANGED <<ep, ce, bound, tx, hc, cs, cc, want, turns, fails, restarts, losses, viol, ev>>
    /\ UNCHANGED aux

\* The prompt. A load that ended on the session the claim names: prompted. On another: the claim is given up and the turn
\* begins again on that session (PromptFollowsClaim, reload_under_claim), or, before PR 2001, it was prompted anyway.
\* RG3: what is prompted is the session its own epoch's conversation is bound to.
Prompt ==
    /\ ph = "ready"
    /\ IF hs = cs \/ ~PromptFollowsClaim
       THEN /\ tx' = [tx EXCEPT ![hs] = TRUE]
            /\ want' = 0 /\ ph' = "idle" /\ cs' = 0 /\ cc' = 0
            /\ viol' = IF ce[cc] = ep /\ bound[cc] = hs THEN viol ELSE viol \cup {"RG3"}
            /\ ev' = ev \cup {"prompted"} \cup (IF ep = 2 THEN {"epoch2"} ELSE {})
       ELSE /\ ph' = "idle" /\ cs' = 0 /\ cc' = 0 /\ ev' = ev \cup {"gaveup"}
            /\ UNCHANGED <<tx, want, viol>>
    /\ UNCHANGED <<ep, ce, bound, used, pm, hs, hc, turns, fails, restarts, losses>>
    /\ UNCHANGED aux

\* The turn ends after the claim and before the prompt (a room end's stop, a process that died): the claim is given up, the
\* post still waits, and the session it made has no transcript.
Fail ==
    /\ ph \in {"claimed", "ready"} /\ fails < MaxFails
    /\ fails' = fails + 1 /\ ph' = "idle" /\ cs' = 0 /\ cc' = 0
    /\ UNCHANGED <<ep, ce, bound, tx, used, pm, hs, hc, want, turns, restarts, losses, viol, ev>>
    /\ UNCHANGED aux

Host == Prepare \/ Ensure \/ BeginToday \/ BeginDesign \/ Reload \/ Prompt

Next == Post \/ Join \/ Restart \/ LoseLane \/ Host \/ Fail \/ OtherLane \/ Wake

Spec == Init /\ [][Next]_vars
        /\ WF_vars(Prepare) /\ WF_vars(Ensure) /\ WF_vars(BeginToday) /\ WF_vars(BeginDesign)
        /\ WF_vars(Reload) /\ WF_vars(Prompt)

\* RG1. An epoch has one conversation.
OneConversationPerEpoch == \A c1, c2 \in Ids : (ce[c1] /= 0 /\ ce[c1] = ce[c2]) => c1 = c2

\* RG2. A session is bound to at most one conversation.
SessionBoundOnce == \A s \in Ids : Cardinality(Holds(s)) <= 1

\* RG3. A room turn prompts the session its own epoch's conversation is bound to.
PromptsItsBinding == "RG3" \notin viol

\* RG5. A rebind never overwrites a binding the host had not seen (another lane's).
KeepsOthersBinding == "LOST" \notin viol

\* RG6. A wake's session is never a conversation's binding: the next ordinary message binds its own.
WakeBindsNothing == \A c \in Ids : bound[c] \notin wk

\* RG4. A turn that is wanted is prompted, whatever a load ended on: no state it cannot leave.
Progress == (want = 1) ~> (want = 0)

\* ---- reachability (each is expected to FAIL: the state it denies can happen, so a pass elsewhere is not vacuous)
NeverPrompted == "prompted" \notin ev
NeverRebound == "rebound" \notin ev
NeverHave == "have" \notin ev
NeverGaveUp == "gaveup" \notin ev
NeverRefused == "refused" \notin ev
NeverEpoch2 == "epoch2" \notin ev
NeverMixed == "mixed" \notin ev
NeverOther == "other" \notin ev
NeverWake == "wake" \notin ev
NeverStale == "stale" \notin ev
=============================================================================
