------------------------- MODULE PeopleShareLeave -------------------------
(***************************************************************************)
(* People share (design 2026-12-06) plus LEAVE (design 2026-12-07): the    *)
(* invited person (Ben) ends the lends of ONE sharer's computers (Kai's)   *)
(* from his own side.  Copy of ../2026-12-06-people-share/model, with:    *)
(*   cloud  LeaveAsk / LeaveDo: a request that NAMES the membership it     *)
(*          saw (invite id); one batch marks that membership "left" (final,*)
(*          never restored by an undo), records it in leftMs (listed to    *)
(*          the Mac), and revokes Ben's still-open bound invites           *)
(*   Mac    the pull's FORGET step also forgets a person (and binding)     *)
(*          whose invite is in the left list, before un-revoke and bind,   *)
(*          and marks that person's open invites revoked                   *)
(*   Accept refuses a used invite (single use, as the code does)           *)
(* The contact is untouched by a Leave: chat and the pair stay.            *)
(*                                                                         *)
(* Break flags added (FALSE in the design run):                            *)
(*   LeaveAsCut        L-B1 Leave only cuts (an owner's undo restores it)  *)
(*   LeaveKeepsInvites L-B2 Leave leaves Ben's open bound invites alone    *)
(*   AcceptReuse       L-B3 a used invite can be accepted again            *)
(*   NoLeftList        L-B4 the Mac gets no left list (today's gone-from-  *)
(*                          list handling: binding cut, person kept)       *)
(*   LeaveUnnamed      L-B5 the request does not name a membership         *)
(* and the earlier ones (IgnoreEnder ... UndoAnyCut).                      *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Agents, MaxResets, MaxEnds, MaxUndos, MaxFresh, MaxInv, MaxEpoch, MaxLeaves,
          IgnoreEnder, UndoEither, NoInsertCode, BearerToken, IgnoreMadeBase,
          SkipFresh, PullSplit, FreshKeepsBase, ReopenAnyBase, ShareIgnoresLive,
          UndoAnyCut,
          LeaveAsCut, LeaveKeepsInvites, AcceptReuse, NoLeftList, LeaveUnnamed,
          WithEve

Accts      == {"Kai", "Ben", "Eve"}
People     == {"Ben", "Eve"}
CodeOwners == {"Kai", "Ben"}
SharePeople == {"Ben"}
LeavePeople == {"Ben"}
AddPairs   == {<<"Ben", "Kai">>, <<"Kai", "Ben">>} \cup (IF WithEve THEN {<<"Eve", "Kai">>} ELSE {})
PairOf(ad, ow) == IF ad = "Kai" THEN ow ELSE ad

NoContact == [ex |-> FALSE, live |-> FALSE, epoch |-> 0, base |-> 0,
              ender |-> "none", cutCm |-> FALSE, by |-> "none"]
NoCm      == [st |-> "none", inv |-> 0]          \* st: none | live | cut | left
NoPerson  == [ex |-> FALSE, base |-> 0, lends |-> {}, susp |-> FALSE, invs |-> {}]
NoBinding == [ex |-> FALSE, epoch |-> 0, inv |-> 0, live |-> FALSE, rest |-> FALSE]
NoView    == [c |-> NoContact, cm |-> NoCm, left |-> {}]

VARIABLES
  code, contact, cm, inv, nInv, msgs, leftMs,
  reqs, cards, leaveReqs,
  view, person, binding, freshPending,
  resets, ends, undos, freshes, leaves,
  gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse,
  snapL, snapCm, snapOk, touched, undoPending, justRestored,
  lg, viewLg, lendLg, asked, leftForgot, useAfterLeave

cloudV  == <<code, contact, cm, inv, nInv, msgs, leftMs>>
knowV   == <<reqs, cards, leaveReqs>>
macV    == <<view, person, binding, freshPending>>
boundV  == <<resets, ends, undos, freshes, leaves>>
leaveG  == <<lg, viewLg, lendLg, asked, leftForgot, useAfterLeave>>
ghostV  == <<gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse,
             snapL, snapCm, snapOk, touched, undoPending, leaveG>>
vars    == <<cloudV, knowV, macV, boundV, ghostV, justRestored>>

NoRestore == justRestored' = [p \in People |-> FALSE]

Init ==
  /\ code = [u \in CodeOwners |-> 0]
  /\ contact = [p \in People |-> NoContact]
  /\ cm = [p \in People |-> NoCm]
  /\ inv = [i \in 1..MaxInv |-> [for |-> "none", madeBase |-> 0, revoked |-> FALSE,
                                  accepted |-> FALSE, macRev |-> FALSE, gen |-> 0, oal |-> FALSE]]
  /\ nInv = 0
  /\ msgs = {}
  /\ leftMs = [p \in People |-> {}]
  /\ reqs = {}
  /\ cards = [x \in Accts |-> {}]
  /\ leaveReqs = {}
  /\ view = [p \in People |-> NoView]
  /\ person = [p \in People |-> NoPerson]
  /\ binding = [p \in People |-> NoBinding]
  /\ freshPending = [p \in People |-> FALSE]
  /\ resets = [u \in CodeOwners |-> 0] /\ ends = 0 /\ undos = 0 /\ freshes = 0 /\ leaves = 0
  /\ gen = [p \in People |-> 0]
  /\ viewGen = [p \in People |-> 0]
  /\ lendGen = [p \in People |-> [a \in Agents |-> 0]]
  /\ sharedSince = [p \in People |-> FALSE]
  /\ stopped = [p \in People |-> {}]
  /\ viol = {} /\ uses = {} /\ undoUse = FALSE
  /\ snapL = [p \in People |-> {}]
  /\ snapCm = [p \in People |-> NoCm]
  /\ snapOk = [p \in People |-> FALSE]
  /\ touched = [p \in People |-> FALSE]
  /\ undoPending = [p \in People |-> FALSE]
  /\ justRestored = [p \in People |-> FALSE]
  /\ lg = [p \in People |-> 0]
  /\ viewLg = [p \in People |-> 0]
  /\ lendLg = [p \in People |-> [a \in Agents |-> 0]]
  /\ asked = [p \in People |-> {}]
  /\ leftForgot = FALSE
  /\ useAfterLeave = FALSE

-----------------------------------------------------------------------------
(* 1. codes (unchanged) *)
ResetCode(u) ==
  /\ resets[u] < MaxResets
  /\ code' = [code EXCEPT ![u] = @ + 1]
  /\ resets' = [resets EXCEPT ![u] = @ + 1]
  /\ NoRestore
  /\ UNCHANGED <<contact, cm, inv, nInv, msgs, leftMs, knowV, macV, ends, undos, freshes, leaves, ghostV>>

AddRead(ad, ow) ==
  /\ <<ad, ow>> \in AddPairs
  /\ [ad |-> ad, ow |-> ow, v |-> code[ow]] \notin reqs
  /\ reqs' = reqs \cup {[ad |-> ad, ow |-> ow, v |-> code[ow]]}
  /\ NoRestore
  /\ UNCHANGED <<cloudV, cards, leaveReqs, macV, boundV, ghostV>>

AddInsert(r) ==
  LET p == PairOf(r.ad, r.ow)
      c == contact[p]
  IN
  /\ r \in reqs
  /\ NoInsertCode \/ r.v = code[r.ow]
  /\ \/ /\ ~c.ex
        /\ contact' = [contact EXCEPT ![p] = [ex |-> TRUE, live |-> TRUE, epoch |-> 1,
                                              base |-> 1, ender |-> "none", cutCm |-> FALSE,
                                              by |-> r.ad]]
        /\ UNCHANGED freshes
     \/ /\ c.ex /\ ~c.live
        /\ c.ender = r.ad \/ IgnoreEnder
        /\ freshes < MaxFresh /\ c.epoch < MaxEpoch
        /\ contact' = [contact EXCEPT ![p] = [ex |-> TRUE, live |-> TRUE, epoch |-> c.epoch + 1,
                                              base |-> IF FreshKeepsBase THEN c.base ELSE c.epoch + 1,
                                              ender |-> "none", cutCm |-> FALSE, by |-> r.ad]]
        /\ freshes' = freshes + 1
  /\ gen' = [gen EXCEPT ![p] = @ + 1]
  /\ sharedSince' = [sharedSince EXCEPT ![p] = FALSE]
  /\ NoRestore
  /\ UNCHANGED <<code, cm, inv, nInv, msgs, leftMs, knowV, macV, resets, ends, undos, leaves,
                 viewGen, lendGen, stopped, viol, uses, undoUse,
                 snapL, snapCm, snapOk, touched, undoPending, leaveG>>

(* 3. either side ends a live pair; the cloud membership is cut in the same statement *)
End(x, p) ==
  LET c == contact[p] IN
  /\ x \in {"Kai", p} /\ c.ex /\ c.live /\ ends < MaxEnds
  /\ contact' = [contact EXCEPT ![p] = [c EXCEPT !.live = FALSE, !.ender = x,
                                                 !.cutCm = (cm[p].st = "live"), !.by = x]]
  /\ cm' = IF cm[p].st = "live" THEN [cm EXCEPT ![p].st = "cut"] ELSE cm
  /\ ends' = ends + 1
  /\ snapL' = [snapL EXCEPT ![p] = IF person[p].ex THEN person[p].lends ELSE {}]
  /\ snapCm' = [snapCm EXCEPT ![p] = cm[p]]
  \* P6 reads "restores what they had": excluded, an End taken before the Mac has pulled the current
  \* start or every leave (what a leave ended is not something an undo gives back)
  /\ snapOk' = [snapOk EXCEPT ![p] = (viewGen[p] = gen[p] /\ ~freshPending[p] /\ viewLg[p] = lg[p])]
  /\ touched' = [touched EXCEPT ![p] = FALSE]
  /\ undoPending' = [undoPending EXCEPT ![p] = FALSE]
  /\ NoRestore
  /\ UNCHANGED <<code, inv, nInv, msgs, leftMs, knowV, macV, resets, undos, freshes, leaves,
                 gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse, leaveG>>

(* 4. the ender undoes: base kept, cm restored (exactly what the end cut; never a left one) *)
Undo(x, p) ==
  LET c == contact[p] IN
  /\ x \in {"Kai", p} /\ c.ex /\ ~c.live
  /\ c.ender = x \/ UndoEither
  /\ undos < MaxUndos /\ c.epoch < MaxEpoch
  /\ contact' = [contact EXCEPT ![p] = [c EXCEPT !.live = TRUE, !.epoch = c.epoch + 1,
                                                 !.ender = "none", !.cutCm = FALSE, !.by = x]]
  /\ cm' = IF cm[p].st = "cut" /\ (c.cutCm \/ UndoAnyCut)
           THEN [cm EXCEPT ![p].st = "live"] ELSE cm
  /\ undos' = undos + 1
  /\ undoPending' = [undoPending EXCEPT ![p] = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, inv, nInv, msgs, leftMs, knowV, macV, resets, ends, freshes, leaves,
                 gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse,
                 snapL, snapCm, snapOk, touched, leaveG>>

-----------------------------------------------------------------------------
(* LEAVE.  The app names the membership it sees (its invite id).  One cloud batch: the membership
   becomes "left" (a cut one too: an owner's undo then restores nothing), the id is listed to the Mac,
   and the person's still-open bound invites are revoked.  A copy naming an older membership does
   nothing.  The contact is not touched. *)
LeaveAsk(p) ==
  /\ p \in LeavePeople
  /\ cm[p].st \in {"live", "cut"}
  /\ <<p, cm[p].inv>> \notin leaveReqs
  /\ leaveReqs' = leaveReqs \cup {<<p, cm[p].inv>>}
  /\ asked' = [asked EXCEPT ![p] = @ \cup {cm[p].inv}]
  /\ NoRestore
  /\ UNCHANGED <<cloudV, reqs, cards, macV, boundV, gen, viewGen, lendGen, sharedSince, stopped, viol,
                 uses, undoUse, snapL, snapCm, snapOk, touched, undoPending,
                 lg, viewLg, lendLg, leftForgot, useAfterLeave>>

LeaveDo(r) ==
  LET p == r[1]
      i == r[2]
      j == cm[p].inv
  IN
  /\ r \in leaveReqs
  /\ leaves < MaxLeaves
  /\ cm[p].st \in {"live", "cut"}
  /\ cm[p].inv = i \/ LeaveUnnamed
  /\ cm' = IF LeaveAsCut
             THEN (IF cm[p].st = "live" THEN [cm EXCEPT ![p].st = "cut"] ELSE cm)
             ELSE [cm EXCEPT ![p] = [st |-> "left", inv |-> j]]
  /\ leftMs' = [leftMs EXCEPT ![p] = @ \cup {j}]
  /\ inv' = [k \in 1..MaxInv |->
               IF k <= nInv /\ inv[k].for = p /\ ~inv[k].accepted /\ ~inv[k].revoked
               THEN [inv[k] EXCEPT !.oal = TRUE, !.revoked = ~LeaveKeepsInvites]
               ELSE inv[k]]
  /\ leaves' = leaves + 1
  /\ lg' = [lg EXCEPT ![p] = @ + 1]
  /\ touched' = [touched EXCEPT ![p] = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, contact, nInv, msgs, knowV, macV, resets, ends, undos, freshes,
                 gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse,
                 snapL, snapCm, snapOk, undoPending,
                 viewLg, lendLg, asked, leftForgot, useAfterLeave>>

-----------------------------------------------------------------------------
MacOpen(i) == ~inv[i].macRev /\ ~inv[i].accepted
BLive(p) == binding[p].ex /\ binding[p].live

Share(a, p) ==
  LET vc  == view[p].c
      pb  == vc.base
      per0 == IF person[p].ex THEN person[p]
              ELSE [ex |-> TRUE, base |-> pb, lends |-> {}, susp |-> FALSE, invs |-> {}]
      reuse == {i \in 1..nInv : inv[i].for = p /\ MacOpen(i) /\ inv[i].madeBase = pb}
  IN
  /\ p \in SharePeople
  /\ vc.ex
  /\ vc.live \/ ShareIgnoresLive
  /\ IF BLive(p)
       THEN /\ person' = [person EXCEPT ![p] = [per0 EXCEPT !.lends = @ \cup {a}]]
            /\ UNCHANGED <<inv, nInv, msgs>>
       ELSE IF reuse # {}
         THEN \E i \in reuse :
                /\ person' = [person EXCEPT ![p] = [per0 EXCEPT !.lends = @ \cup {a}, !.invs = @ \cup {i}]]
                /\ msgs' = msgs \cup {<<p, i, vc.epoch>>}
                /\ UNCHANGED <<inv, nInv>>
         ELSE /\ nInv < MaxInv
              /\ person' = [person EXCEPT ![p] = [per0 EXCEPT !.lends = @ \cup {a}, !.invs = @ \cup {nInv + 1}]]
              /\ nInv' = nInv + 1
              /\ inv' = [inv EXCEPT ![nInv + 1] = [for |-> p, madeBase |-> pb, revoked |-> FALSE,
                                                   accepted |-> FALSE, macRev |-> FALSE,
                                                   gen |-> viewGen[p], oal |-> FALSE]]
              /\ msgs' = msgs \cup {<<p, nInv + 1, vc.epoch>>}
  /\ sharedSince' = [sharedSince EXCEPT ![p] = TRUE]
  /\ lendGen' = [lendGen EXCEPT ![p][a] = viewGen[p]]
  \* the real count of leaves at the grant (not the Mac's view): a share after a leave is Kai's new act
  /\ lendLg' = [lendLg EXCEPT ![p][a] = lg[p]]
  /\ stopped' = [stopped EXCEPT ![p] = @ \ {a}]
  /\ touched' = [touched EXCEPT ![p] = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, contact, cm, leftMs, knowV, view, binding, freshPending, boundV,
                 gen, viewGen, viol, uses, undoUse, snapL, snapCm, snapOk, undoPending,
                 lg, viewLg, asked, leftForgot, useAfterLeave>>

Deliver(m) ==
  LET p == m[1] IN
  /\ m \in msgs
  /\ contact[p].live /\ contact[p].epoch = m[3]
  /\ m[2] \notin cards[p]
  /\ cards' = [cards EXCEPT ![p] = @ \cup {m[2]}]
  /\ NoRestore
  /\ UNCHANGED <<cloudV, reqs, leaveReqs, macV, boundV, ghostV>>

StealCard(i) ==
  /\ WithEve
  /\ i \in cards["Ben"] \ cards["Eve"]
  /\ cards' = [cards EXCEPT !["Eve"] = @ \cup {i}]
  /\ NoRestore
  /\ UNCHANGED <<cloudV, reqs, leaveReqs, macV, boundV, ghostV>>

Reopen(p) ==
  /\ p \in SharePeople
  /\ view[p].c.live
  /\ person[p].ex /\ person[p].lends # {} /\ ~person[p].susp
  /\ \E i \in 1..nInv :
        /\ inv[i].for = p /\ MacOpen(i)
        /\ ReopenAnyBase \/ inv[i].madeBase = view[p].c.base
        /\ <<p, i, view[p].c.epoch>> \notin msgs
        /\ msgs' = msgs \cup {<<p, i, view[p].c.epoch>>}
  /\ NoRestore
  /\ UNCHANGED <<code, contact, cm, inv, nInv, leftMs, knowV, macV, boundV, ghostV>>

StopShare(a, p) ==
  /\ person[p].ex /\ a \in person[p].lends
  /\ person' = [person EXCEPT ![p].lends = @ \ {a}]
  /\ inv' = IF person[p].lends = {a} /\ ~BLive(p)
              THEN [i \in 1..MaxInv |-> IF i <= nInv /\ inv[i].for = p /\ MacOpen(i)
                                        THEN [inv[i] EXCEPT !.macRev = TRUE] ELSE inv[i]]
              ELSE inv
  /\ stopped' = [stopped EXCEPT ![p] = @ \cup {a}]
  /\ touched' = [touched EXCEPT ![p] = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, contact, cm, nInv, msgs, leftMs, knowV, view, binding, freshPending, boundV,
                 gen, viewGen, lendGen, sharedSince, viol, uses, undoUse,
                 snapL, snapCm, snapOk, undoPending, leaveG>>

CloudRevoke(i) ==
  /\ i <= nInv /\ inv[i].macRev /\ ~inv[i].revoked
  /\ inv' = [inv EXCEPT ![i].revoked = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, contact, cm, nInv, msgs, leftMs, knowV, macV, boundV, ghostV>>

(* 9. x presents a token it holds.  A used invite is refused (single use) unless AcceptReuse. *)
Accept(x, i) ==
  /\ x \in People /\ i \in cards[x]
  /\ inv[i].for = x \/ BearerToken
  /\ ~inv[i].revoked
  /\ AcceptReuse \/ ~inv[i].accepted
  /\ contact[x].live
  /\ inv[i].madeBase = contact[x].base \/ IgnoreMadeBase
  /\ cm[x].st # "live"
  /\ cm' = [cm EXCEPT ![x] = [st |-> "live", inv |-> i]]
  /\ inv' = [inv EXCEPT ![i].accepted = TRUE]
  /\ touched' = [touched EXCEPT ![x] = TRUE]
  /\ NoRestore
  /\ UNCHANGED <<code, contact, nInv, msgs, leftMs, knowV, macV, boundV,
                 gen, viewGen, lendGen, sharedSince, stopped, viol, uses, undoUse,
                 snapL, snapCm, snapOk, undoPending, leaveG>>

-----------------------------------------------------------------------------
(* 10. the Mac's pull, under the Mac's lock *)
InvOk(i, p, base) ==
  /\ i \in 1..nInv
  /\ inv[i].for = p \/ BearerToken
  /\ inv[i].madeBase = base \/ IgnoreMadeBase

\* the Mac's own record of the person and binding is of a membership that left
LeftHit(per, b, left) ==
  ~NoLeftList /\ ((per.ex /\ per.invs \cap left # {}) \/ (b.ex /\ b.inv \in left))

StaleBy(per, b, base, left) ==
  (per.ex /\ per.base < base) \/ (b.ex /\ b.epoch < base) \/ LeftHit(per, b, left)

FreshPer(per, b, base, left) == IF StaleBy(per, b, base, left) THEN NoPerson ELSE per
FreshB(per, b, base, left)   == IF StaleBy(per, b, base, left) THEN NoBinding ELSE b
\* what the forget does to the Mac's invites: the person's open ones are revoked
LeftInv(per, b, left, p) ==
  IF LeftHit(per, b, left)
  THEN [k \in 1..MaxInv |-> IF k <= nInv /\ inv[k].for = p /\ MacOpen(k)
                            THEN [inv[k] EXCEPT !.macRev = TRUE] ELSE inv[k]]
  ELSE inv

Susp(per, v) == IF per.ex THEN [per EXCEPT !.susp = ~v.c.live] ELSE per

BindStep(b, v, p) ==
  IF v.cm.st = "live" THEN
     IF b.ex /\ b.live THEN b
     ELSE IF b.ex /\ b.inv = v.cm.inv THEN [b EXCEPT !.live = TRUE, !.rest = TRUE]
     ELSE IF InvOk(v.cm.inv, p, v.c.base)
          THEN [ex |-> TRUE, epoch |-> v.c.epoch, inv |-> v.cm.inv, live |-> TRUE, rest |-> FALSE]
          ELSE b
  ELSE IF v.cm.st \in {"cut", "left"} /\ b.ex THEN [b EXCEPT !.live = FALSE]
  ELSE b

PullGhosts(p, v) ==
  /\ viewGen' = [viewGen EXCEPT ![p] = gen[p]]
  /\ viewLg' = [viewLg EXCEPT ![p] = lg[p]]
  /\ justRestored' = [q \in People |->
                        IF q = p THEN undoPending[p] /\ v.c.live /\ ~touched[p] /\ snapOk[p]
                        ELSE FALSE]
  /\ undoPending' = [undoPending EXCEPT ![p] = FALSE]

PullRest == UNCHANGED <<code, contact, cm, nInv, msgs, leftMs, knowV, boundV, gen, lendGen, sharedSince,
                        stopped, viol, uses, undoUse, snapL, snapCm, snapOk, touched,
                        lg, lendLg, asked, useAfterLeave>>

MacPull(p) ==
  LET v  == [c |-> contact[p], cm |-> cm[p], left |-> leftMs[p]]
      lf == IF SkipFresh THEN {} ELSE v.left
      p1 == IF SkipFresh THEN person[p] ELSE FreshPer(person[p], binding[p], v.c.base, v.left)
      b1 == IF SkipFresh THEN binding[p] ELSE FreshB(person[p], binding[p], v.c.base, v.left)
  IN
  /\ PullSplit = 0
  /\ view' = [view EXCEPT ![p] = v]
  /\ person' = [person EXCEPT ![p] = Susp(p1, v)]
  /\ binding' = [binding EXCEPT ![p] = BindStep(b1, v, p)]
  /\ inv' = LeftInv(person[p], binding[p], v.left, p)
  /\ leftForgot' = (leftForgot \/ LeftHit(person[p], binding[p], v.left))
  /\ <<view', person', binding'>> # <<view, person, binding>> \/ viewGen[p] # gen[p]
       \/ undoPending[p] \/ viewLg[p] # lg[p]
  /\ PullGhosts(p, v)
  /\ UNCHANGED freshPending
  /\ PullRest

MacPullA(p) ==
  LET v == [c |-> contact[p], cm |-> cm[p], left |-> leftMs[p]] IN
  /\ PullSplit # 0
  /\ view' = [view EXCEPT ![p] = v]
  /\ person' = [person EXCEPT ![p] = Susp(person[p], v)]
  /\ binding' = IF PullSplit = 1 THEN [binding EXCEPT ![p] = BindStep(binding[p], v, p)]
                ELSE binding
  /\ freshPending' = [freshPending EXCEPT ![p] = TRUE]
  /\ <<view', person', binding', freshPending'>> # <<view, person, binding, freshPending>>
       \/ viewGen[p] # gen[p] \/ undoPending[p] \/ viewLg[p] # lg[p]
  /\ PullGhosts(p, v)
  /\ UNCHANGED <<inv, leftForgot>>
  /\ PullRest

MacPullB(p) ==
  LET v  == view[p]
      p1 == FreshPer(person[p], binding[p], v.c.base, v.left)
      b1 == FreshB(person[p], binding[p], v.c.base, v.left)
  IN
  /\ PullSplit # 0 /\ freshPending[p]
  /\ person' = [person EXCEPT ![p] = p1]
  /\ binding' = [binding EXCEPT ![p] = IF PullSplit = 2 THEN BindStep(b1, v, p) ELSE b1]
  /\ inv' = LeftInv(person[p], binding[p], v.left, p)
  /\ leftForgot' = (leftForgot \/ LeftHit(person[p], binding[p], v.left))
  /\ freshPending' = [freshPending EXCEPT ![p] = FALSE]
  /\ NoRestore
  /\ UNCHANGED <<view, code, contact, cm, nInv, msgs, leftMs, knowV, boundV, gen, viewGen, viewLg, lendGen,
                 sharedSince, stopped, viol, uses, undoUse, snapL, snapCm, snapOk, touched, undoPending,
                 lg, lendLg, asked, useAfterLeave>>

(* 11. x runs agent a on the Mac. Property checks are folded into viol. *)
Pulled(x) == viewGen[x] = gen[x]
LeftSeen(x) == viewLg[x] = lg[x]

Use(x, a) ==
  /\ x \in People
  /\ person[x].ex /\ a \in person[x].lends /\ ~person[x].susp /\ BLive(x)
  /\ LET b == binding[x]
         bad == (IF ~sharedSince[x] /\ Pulled(x) THEN {"P3"} ELSE {})
                \cup (IF x = "Eve" \/ inv[b.inv].for # x THEN {"P4"} ELSE {})
                \cup (IF Pulled(x) /\ (lendGen[x][a] # gen[x] \/ inv[b.inv].gen # gen[x])
                      THEN {"P5"} ELSE {})
                \cup (IF a \in stopped[x] THEN {"P7"} ELSE {})
                \* L1: once the Mac has pulled every leave, nothing of a left membership serves
                \cup (IF LeftSeen(x) /\ (b.inv \in leftMs[x] \/ person[x].invs \cap leftMs[x] # {})
                      THEN {"L1"} ELSE {})
                \* L2: ... and no lend granted before the last leave serves
                \cup (IF LeftSeen(x) /\ lendLg[x][a] # lg[x] THEN {"L2"} ELSE {})
     IN /\ viol' = viol \cup bad
        /\ uses' = uses \cup {x}
        /\ undoUse' = (undoUse \/ b.rest)
        \* witness: a Use after a leave the Mac has already pulled (the member came back by a new share)
        /\ useAfterLeave' = (useAfterLeave \/ (lg[x] > 0 /\ LeftSeen(x)))
  /\ <<viol', uses', undoUse', useAfterLeave'>> # <<viol, uses, undoUse, useAfterLeave>>
  /\ NoRestore
  /\ UNCHANGED <<cloudV, knowV, macV, boundV, gen, viewGen, lendGen, sharedSince, stopped,
                 snapL, snapCm, snapOk, touched, undoPending,
                 lg, viewLg, lendLg, asked, leftForgot>>

Next ==
  \/ \E u \in CodeOwners : ResetCode(u)
  \/ \E pr \in AddPairs : AddRead(pr[1], pr[2])
  \/ \E r \in reqs : AddInsert(r)
  \/ \E x \in Accts, p \in People : End(x, p) \/ Undo(x, p)
  \/ \E p \in People : LeaveAsk(p)
  \/ \E r \in leaveReqs : LeaveDo(r)
  \/ \E a \in Agents, p \in People : Share(a, p) \/ StopShare(a, p)
  \/ \E m \in msgs : Deliver(m)
  \/ \E i \in 1..MaxInv : StealCard(i) \/ CloudRevoke(i)
  \/ \E p \in People : Reopen(p) \/ MacPull(p) \/ MacPullA(p) \/ MacPullB(p)
  \/ \E x \in People, i \in 1..MaxInv : Accept(x, i)
  \/ \E x \in People, a \in Agents : Use(x, a)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
ReLive(p) == contact[p].ex /\ ~contact[p].live /\ contact'[p].live
P1 == [][\A p \in People : ReLive(p) => contact'[p].by = contact[p].ender]_vars

P2 == [][\A r \in reqs : (r.v # code[r.ow] /\ AddInsert(r)) => contact' = contact]_vars

P3 ==
  /\ \A i \in 1..nInv : inv[i].for \in SharePeople
  /\ \A p \in People : Pulled(p) /\ ~freshPending[p] =>
        ((person[p].ex \/ binding[p].ex) => sharedSince[p])
  /\ "P3" \notin viol

P4 ==
  /\ \A p \in People : binding[p].ex => inv[binding[p].inv].for = p
  /\ ~binding["Eve"].ex
  /\ "P4" \notin viol

P5 == "P5" \notin viol

LendsOf(p) == IF person[p].ex THEN person[p].lends ELSE {}
P6 == \A p \in People : justRestored[p] =>
        /\ LendsOf(p) = snapL[p]
        /\ BLive(p) <=> snapCm[p].st = "live"
        /\ BLive(p) => binding[p].inv = snapCm[p].inv

P7 == "P7" \notin viol

P8 == \A p \in People : cm[p].st = "live" => inv[cm[p].inv].madeBase = contact[p].base

(* LEAVE properties *)
\* L1 a left membership serves nothing once the Mac has pulled the leave
L1 == "L1" \notin viol
\* L2 a lend granted before the last leave serves nothing once the Mac has pulled it
L2 == "L2" \notin viol
\* L3 a left membership never becomes live again (no undo, no re-accept of its used invite)
L3 == \A p \in People : cm[p].st = "live" => cm[p].inv \notin leftMs[p]
\* L4 no membership comes from an invite that was open (and bound to the person) at a leave
L4 == \A p \in People : cm[p].st = "live" => ~inv[cm[p].inv].oal
\* L5 a leave ends only a membership its request named
L5 == \A p \in People : leftMs[p] \subseteq asked[p]

(* sanity witnesses: each must be VIOLATED *)
NoBenUse      == "Ben" \notin uses
NoLeftForgot  == ~leftForgot
NoUseAfterLeave == ~useAfterLeave
NoLeftCut     == \A p \in People : cm[p].st # "left"
NoFreshByEnder == freshes = 0
=============================================================================
