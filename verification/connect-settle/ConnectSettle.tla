---------------------------- MODULE ConnectSettle ----------------------------
(***************************************************************************)
(* One connect card (cards/connect.rs, architect design 2026-12-18) for a  *)
(* Composio app, settled while the owner may say no, the clock may expire  *)
(* it, the host may restart, and the owner may disconnect the app          *)
(* (market/removal.rs remove_composio) at any time.                        *)
(*                                                                         *)
(* A Composio id (composio-<toolkit>) is reused on a reconnect and has no  *)
(* tombstone or core close mark, so a grant that lands after a disconnect  *)
(* has finished is never taken back by anyone and silently reaches the     *)
(* next account of that app. `gen` stands for the per-app removal          *)
(* generation the design adds: mark_owed bumps it under the connector lock.*)
(*                                                                         *)
(* Settle (one actor, any trigger: connectCheck, oauth finish, the sweep): *)
(*   under the connector lock: the app is not owed; claim the card         *)
(*   (card_claim) and keep g0 = gen ON THE CLAIM (durable)  (ClaimNotOwed),*)
(*   read the pending account at Composio (network, no lock),              *)
(*   under the connector lock: not owed and gen = g0  (CheckAtGrant), and  *)
(*   mark the claim "granting" (durable)  (MarkGranting),                  *)
(*   grant: `kith <agent> connect` (a subprocess, no lock held; kith-auth  *)
(*   refuses while the app is owed: its service file is gone),             *)
(*   under the connector lock: owed or gen # g0 -> take the grant back and *)
(*   void the card, else save the card (Compensate).                       *)
(* Once marked granting, a claim ends only saved or voided, never released:*)
(* a refused or failed grant goes to the post-check too.                   *)
(* A restart loses settle's place; the claim and its g0 stay in the store. *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
    UseClaim,      \* settle takes the card's claim, so a no or the clock can't close it mid-settle
    ClaimNotOwed,  \* the claim takes g0 under the connector lock, and only while the app is not owed
    MarkGranting,  \* before the grant, the claim row records "granting" (durable): from then on it ends saved or voided
    CheckAtGrant,  \* the pre-grant check under the lock: not owed and gen = g0
    Compensate,    \* the post-grant check under the lock: a moved gen takes the grant back
    DurableG0,     \* g0 is stored with the claim; a resumed claim runs the post-check first
    RefuseOwed,    \* kith-auth refuses a connect while the app is owed (the code as it is)
    CrashPossible, \* one host restart
    MaxTries,      \* settle attempts (triggers)
    MaxRetries     \* settle_owed retries of a removal whose re-read still found a holder

VARIABLES
    card,        \* open | claimed | saved | denied | expired | voided
    acct,        \* the card's pending Composio account: pending | active | deleted
    owed,        \* composio.release_owed holds the app (removal.rs mark_owed .. clear_owed)
    gen,         \* the app's removal generation (bumped by mark_owed)
    grant,       \* the asking agent holds composio-<toolkit>
    grantGen,    \* ghost: the generation the current grant was judged at (g0 of the settle that made it)
    everGranted, \* ghost: a settle's grant ever landed for this card
    savedGen,    \* ghost: g0 of the settle that saved the card
    spc, seen, g0, cardG0, granting, tries,
    rpc, hs, left, rtries,
    crashes

vars == <<card, acct, owed, gen, grant, grantGen, everGranted, savedGen, spc, seen, g0, cardG0, granting, tries,
          rpc, hs, left, rtries, crashes>>

Cards == {"open", "claimed", "saved", "denied", "expired", "voided"}

TypeOK ==
    /\ card \in Cards
    /\ acct \in {"pending", "active", "deleted"}
    /\ owed \in BOOLEAN /\ grant \in BOOLEAN /\ everGranted \in BOOLEAN /\ granting \in BOOLEAN
    /\ gen \in Nat /\ grantGen \in Nat /\ g0 \in Nat /\ cardG0 \in Nat
    /\ spc \in {"idle", "claimed", "read", "checked", "granted", "resume", "done"}
    /\ rpc \in {"idle", "marked", "disc", "held", "released", "reread", "done", "stuck"}

Init ==
    /\ card = "open" /\ acct = "pending" /\ owed = FALSE /\ gen = 0
    /\ grant = FALSE /\ grantGen = 0 /\ everGranted = FALSE /\ savedGen = 99
    /\ spc = "idle" /\ seen = "pending" /\ g0 = 0 /\ cardG0 = 0 /\ granting = FALSE /\ tries = 0
    /\ rpc = "idle" /\ hs = FALSE /\ left = FALSE /\ rtries = 0
    /\ crashes = 0

Live == {"open", "claimed"}

\* ---------------- settle ----------------
SClaim ==
    /\ spc = "idle" /\ tries < MaxTries /\ card = "open"
    /\ ClaimNotOwed => ~owed
    /\ card' = IF UseClaim THEN "claimed" ELSE card
    /\ g0' = gen /\ cardG0' = gen
    /\ tries' = tries + 1 /\ spc' = "claimed"
    /\ UNCHANGED <<acct, owed, gen, grant, grantGen, everGranted, savedGen, seen, granting, rpc, hs, left, rtries, crashes>>

SRead ==
    /\ spc = "claimed" /\ seen' = acct /\ spc' = "read"
    /\ UNCHANGED <<card, acct, owed, gen, grant, grantGen, everGranted, savedGen, g0, cardG0, granting, tries, rpc, hs, left, rtries, crashes>>

\* the claim goes back (card open again) when the account isn't usable yet or the app is being removed
Unclaim(c) == IF UseClaim /\ c = "claimed" THEN "open" ELSE c

SCheck ==
    /\ spc = "read"
    /\ IF seen = "active" /\ (~CheckAtGrant \/ (~owed /\ gen = g0))
         THEN spc' = "checked" /\ card' = card /\ granting' = MarkGranting
         ELSE spc' = "idle" /\ card' = Unclaim(card) /\ granting' = granting
    /\ UNCHANGED <<acct, owed, gen, grant, grantGen, everGranted, savedGen, seen, g0, cardG0, tries, rpc, hs, left, rtries, crashes>>

SGrant ==
    /\ spc = "checked"
    /\ IF RefuseOwed /\ owed
         THEN \* kith-auth refused. Marked granting: an earlier grant may stand (a resumed claim), so the post-check
              \* decides (it voids, as the app is owed); never marked: nothing was given, the claim goes back
              /\ IF granting
                   THEN spc' = "granted" /\ card' = card /\ granting' = granting
                   ELSE spc' = "idle" /\ card' = Unclaim(card) /\ granting' = FALSE
              /\ UNCHANGED <<grant, grantGen, everGranted>>
         ELSE /\ grant' = TRUE /\ grantGen' = g0 /\ everGranted' = TRUE
              /\ spc' = "granted" /\ card' = card /\ granting' = granting
    /\ UNCHANGED <<acct, owed, gen, savedGen, seen, g0, cardG0, tries, rpc, hs, left, rtries, crashes>>

SPost ==
    /\ spc = "granted"
    /\ IF Compensate /\ (owed \/ gen # g0)
         THEN /\ grant' = FALSE
              /\ card' = IF card \in Live THEN "voided" ELSE card
              /\ savedGen' = savedGen
         ELSE /\ grant' = grant
              /\ card' = IF card \in Live THEN "saved" ELSE card
              /\ savedGen' = IF card \in Live THEN g0 ELSE savedGen
    /\ spc' = "done" /\ granting' = FALSE
    /\ UNCHANGED <<acct, owed, gen, grantGen, everGranted, seen, g0, cardG0, tries, rpc, hs, left, rtries, crashes>>

\* host restart: settle's place is lost; the card row, its claim and (DurableG0) its g0 are in the store
Restart ==
    /\ CrashPossible /\ crashes = 0
    /\ spc \in {"claimed", "read", "checked", "granted"}
    /\ spc' = "resume" /\ crashes' = 1
    /\ UNCHANGED <<card, acct, owed, gen, grant, grantGen, everGranted, savedGen, seen, g0, cardG0, granting, tries, rpc, hs, left, rtries>>

\* at start, a claimed connect card is resumed. Durable: a claim marked "granting" runs the post-check first (a moved gen
\* or a standing owed mark takes the grant back and voids the card), else it grants again (idempotent) and saves; a claim
\* never marked granting gave nothing and is released. Not durable: every claim is released, whatever it gave.
SResume ==
    /\ spc = "resume"
    /\ IF DurableG0 /\ granting
         THEN IF owed \/ gen # cardG0
                THEN /\ grant' = FALSE /\ card' = IF card \in Live THEN "voided" ELSE card
                     /\ spc' = "done" /\ g0' = cardG0 /\ granting' = FALSE
                ELSE /\ grant' = grant /\ card' = card /\ spc' = "checked" /\ g0' = cardG0 /\ granting' = granting
         ELSE /\ grant' = grant /\ card' = Unclaim(card) /\ spc' = "idle" /\ g0' = g0 /\ granting' = FALSE
    /\ UNCHANGED <<acct, owed, gen, grantGen, everGranted, savedGen, seen, cardG0, tries, rpc, hs, left, rtries, crashes>>

\* ---------------- the owner and the clock ----------------
OComplete ==   \* the owner finishes the hosted sign-in
    /\ acct = "pending" /\ acct' = "active"
    /\ UNCHANGED <<card, owed, gen, grant, grantGen, everGranted, savedGen, spc, seen, g0, cardG0, granting, tries, rpc, hs, left, rtries, crashes>>

\* Not now, and the card's deadline: a claimed card can't be closed (store/cards.rs: the claim keeps the clock and a no out)
Closable == IF UseClaim THEN card = "open" ELSE card \in Live
ODeny ==
    /\ Closable /\ card' = "denied"
    /\ UNCHANGED <<acct, owed, gen, grant, grantGen, everGranted, savedGen, spc, seen, g0, cardG0, granting, tries, rpc, hs, left, rtries, crashes>>
Expire ==
    /\ Closable /\ card' = "expired"
    /\ UNCHANGED <<acct, owed, gen, grant, grantGen, everGranted, savedGen, spc, seen, g0, cardG0, granting, tries, rpc, hs, left, rtries, crashes>>

\* ---------------- removal (composioDisconnect / removeConnector on composio-<toolkit>) ----------------
RU == <<card, grantGen, everGranted, savedGen, spc, seen, g0, cardG0, granting, tries, crashes>>
RMark ==     \* mark_owed under the connector lock; the design bumps gen in the same step
    /\ rpc = "idle" /\ owed' = TRUE /\ gen' = gen + 1 /\ rpc' = "marked"
    /\ UNCHANGED <<acct, grant, hs, left, rtries>> /\ UNCHANGED RU
RDisc ==     \* composio::disconnect: the app's accounts go at Composio
    /\ rpc = "marked" /\ acct' = "deleted" /\ rpc' = "disc"
    /\ UNCHANGED <<owed, gen, grant, hs, left, rtries>> /\ UNCHANGED RU
RHolders ==  \* release_all: read the holders ...
    /\ rpc = "disc" /\ hs' = grant /\ rpc' = "held"
    /\ UNCHANGED <<acct, owed, gen, grant, left, rtries>> /\ UNCHANGED RU
RRelease ==  \* ... then take the app from each one read
    /\ rpc = "held" /\ grant' = (grant /\ ~hs) /\ rpc' = "released"
    /\ UNCHANGED <<acct, owed, gen, hs, left, rtries>> /\ UNCHANGED RU
RReread ==   \* read the holders again (outside the lock)
    /\ rpc = "released" /\ left' = grant /\ rpc' = "reread"
    /\ UNCHANGED <<acct, owed, gen, grant, hs, rtries>> /\ UNCHANGED RU
RClear ==    \* an empty re-read ends the mark (clear_owed, under the lock); else settle_owed tries again later
    /\ rpc = "reread"
    /\ IF ~left
         THEN owed' = FALSE /\ rpc' = "done" /\ rtries' = rtries
         ELSE owed' = owed /\ rtries' = rtries + 1 /\ rpc' = IF rtries < MaxRetries THEN "disc" ELSE "stuck"
    /\ UNCHANGED <<acct, gen, grant, hs, left>> /\ UNCHANGED RU

Next ==
    \/ SClaim \/ SRead \/ SCheck \/ SGrant \/ SPost \/ Restart \/ SResume
    \/ OComplete \/ ODeny \/ Expire
    \/ RMark \/ RDisc \/ RHolders \/ RRelease \/ RReread \/ RClear

Spec == Init /\ [][Next]_vars

\* Every action is bounded, and a live card can always be denied or expire, so every history ends in Quiet with the card closed.
Quiet == ~ENABLED Next

\* ---------------- properties ----------------
\* The owner's no (or the deadline) is final: a card that closed that way never gave the agent the app.
ClosedNeverGranted == card \in {"denied", "expired"} => ~everGranted

\* No orphan grant: once everything has run, a grant the agent holds was judged at the app's current generation and its
\* account is still there at Composio, or the app's owed mark still stands (so settle_owed will take it). A stale grant with the mark gone is held for ever and
\* reaches the next account of the app.
NoOrphanGrant == Quiet => (grant => ((grantGen = gen /\ acct = "active") \/ owed))

\* A grant exists only behind a saved card (a voided or closed card left nothing behind).
GrantMeansSaved == Quiet => (grant => card = "saved")

\* A saved card did give access, unless a removal came after it.
SavedMeansGranted == Quiet => ((card = "saved" /\ savedGen = gen) => grant)
=============================================================================
