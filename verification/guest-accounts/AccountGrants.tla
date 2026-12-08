---------------------------- MODULE AccountGrants ----------------------------
(***************************************************************************)
(* Option B of plan.md section 7: connector accounts <id>/<account> and    *)
(* per-agent grants grants[agent][<id>] = <id>/<account>.                  *)
(*                                                                         *)
(* One connector id (plus one reinstall), agents x and y, person p (only   *)
(* x is given to p, so principals are x, y and xp = x@p), accounts host,   *)
(* default, acc2, NRuns runs, two connect actors (app via the host, CLI).  *)
(*                                                                         *)
(* Every numbered step of the design is its own action.  Variants:         *)
(*   Kind     "key" (values injected by kith-auth exec at start) or        *)
(*            "signin" (host per call; composio behaves the same).         *)
(*   Fixes    subset of {"live","checkedOld","valsFirst","incRefs"}:       *)
(*            the proposed design changes (results.md).  {} = as written.  *)
(*            Also "migGen" (migration fenced by install gen) and "rev"  *)
(*            (connect's check-and-set compares the row revision).       *)
(*            Also "ownOnly" (2026-12-08, guest-own-connectors new I2): a  *)
(*            guest run starts only on a profile the person owns; every  *)
(*            account here is the owner's, so xp never starts a server. *)
(*   Broken   one rule dropped, to show the property depends on it.        *)
(*   M4Atomic TRUE: catalog flag and mirror switch are one step.           *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Kind, Fixes, Broken, M4Atomic, MaxRestarts, MaxInc, NRuns, ConnPerProc,
          Procs,        \* connect actors, subset of {"app","cli"}
          RevokeOpts, RemoveOpts, DeleteOpts, MigrateOpts   \* Init choices, subsets of BOOLEAN

None       == "none"
Accts      == {"host", "default", "acc2"}
Named      == {"default", "acc2"}
Principals == {"x", "y", "xp"}
IsPerson(pr) == pr = "xp"
Runs       == 1..NRuns
Fix(f)     == f \in Fixes
Brk(b)     == Broken = b

VARIABLES
  mayRevoke, mayRemove, mayDelete, mayMigrate,       \* optional actions, chosen at Init
  grants,      \* core: principal -> account name or None
  rev,         \* core: per-principal grant row revision, bumped on every change
  refs,        \* core: account profile (refs) exists = account is listed
  closing,     \* core: fix "live" only: account is being deleted / retired
  connClosing, \* core: fix "live" only: connector is being removed
  revoked,     \* core: person p revoked
  vals,        \* Keychain items (key) or oauth slot (signin): incarnation tag, 0 = none
  installed,   \* host: catalog row (and mirror file) present
  vault,       \* host: legacy vault row with values (old path's source)
  migrated,    \* host: catalog marks migrated; the old path keys on this
  mirrorNew,   \* mirror file has the new command (exec / per-account proxy)
  gen,         \* ghost: connector incarnation (reinstall bumps it)
  inc,         \* ghost: account-name incarnation (create / re-make bumps it)
  gGhost,      \* ghost: <<gen, inc>> of the account when the grant was written
  cut,         \* ghost: principals disconnected / revoked since their last owner connect
  cs, runs, del, rm, mig, discLeft, addLeft, restarts

flagsV == <<mayRevoke, mayRemove, mayDelete, mayMigrate>>
hostV  == <<installed, vault, migrated, mirrorNew, gen, inc>>
vars   == <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
            gGhost, cut, cs, runs, del, rm, mig, discLeft, addLeft, restarts>>

PersonOK(pr)   == ~(IsPerson(pr) /\ revoked)
\* ownOnly: granted() and decide refuse a profile whose person is not the run's; all accounts here are the owner's
OwnsAcct(pr)   == ~(Fix("ownOnly") /\ IsPerson(pr))
HeldNow(pr, a) == a # None /\ grants[pr] = a /\ PersonOK(pr)
\* Every grant writer: the row's revision moves whenever its value does.
BumpRev == rev' = [pr \in Principals |-> IF grants'[pr] # grants[pr] THEN rev[pr] + 1 ELSE rev[pr]]
\* What the host's old path can serve for an account (host = the vault row).
Vals(a)    == IF a = "host" THEN (IF vault THEN 1 ELSE 0) ELSE vals[a]
\* What exec / the new per-account host path can use (a host profile holds nothing).
NewVals(a) == IF a = "host" THEN 0 ELSE vals[a]
\* Does the old entry point (connectorRuntime / connectorTarget) answer caller pr?
OldPathServes(pr) ==
  IF ~migrated THEN installed /\ vault                    \* legacy: no grant check
  ELSE /\ Fix("checkedOld")                               \* as written: stopped at m4
       /\ installed /\ grants[pr] # None /\ PersonOK(pr) /\ Vals(grants[pr]) # 0

DoneRun == [ph |-> "done", pr |-> "x", mode |-> "old", prof |-> None, held |-> FALSE,
            seen |-> 0, vinc |-> 0, vchk |-> FALSE, call |-> "none", cprof |-> None,
            cseen |-> 0, ctok |-> 0, cchk |-> FALSE, pok |-> FALSE]
IdleRun    == [DoneRun EXCEPT !.ph = "idle"]
IdleConn(n) == [ph |-> "idle", pr |-> "x", acc |-> None, seen |-> None, left |-> n,
                wasCut |-> FALSE, seenRev |-> 0]
NoDel      == [ph |-> "idle", acc |-> None, inc |-> 0, step |-> 0]
DoneDel    == [NoDel EXCEPT !.ph = "done"]

Init ==
  /\ mayRevoke \in RevokeOpts /\ mayRemove \in RemoveOpts
  /\ mayDelete \in DeleteOpts /\ mayMigrate \in MigrateOpts
  /\ grants = [pr \in Principals |-> IF pr \in {"x", "xp"} THEN "host" ELSE None]
  /\ rev = [pr \in Principals |-> 0]
  /\ refs = [a \in Accts |-> a = "host"]
  /\ closing = [a \in Accts |-> FALSE]
  /\ connClosing = FALSE
  /\ revoked = FALSE
  /\ vals = [a \in Accts |-> 0]
  /\ installed = TRUE /\ vault = TRUE /\ migrated = FALSE /\ mirrorNew = FALSE
  /\ gen = 1
  /\ inc = [a \in Accts |-> IF a = "host" THEN 1 ELSE 0]
  /\ gGhost = [pr \in Principals |-> IF pr \in {"x", "xp"} THEN <<1, 1>> ELSE <<0, 0>>]
  /\ cut = {}
  /\ cs = [c \in Procs |-> IdleConn(ConnPerProc)]
  /\ runs = [r \in Runs |-> IdleRun]
  /\ del = NoDel
  /\ rm = "idle"
  /\ mig = [ph |-> IF mayMigrate THEN "m1" ELSE "done", todo |-> {}, gen |-> 1]
  /\ discLeft = 1 /\ addLeft = 1 /\ restarts = 0

---------------------------------------------------------------------------
(* Connect from the app (through the host) or the CLI.                     *)
(* c1: read the account list and the principal's current grant.            *)
(* c2: people.secretGrant ifHave: write iff the grant still equals c1's.   *)
C1(c, pr, a) ==
  /\ cs[c].ph = "idle" /\ cs[c].left > 0
  /\ installed /\ refs[a] /\ a # grants[pr]
  /\ ~(Fix("live") /\ (closing[a] \/ connClosing))
  /\ cs' = [cs EXCEPT ![c] = [ph |-> "read", pr |-> pr, acc |-> a,
                              seen |-> grants[pr], left |-> cs[c].left,
                              wasCut |-> pr \in cut, seenRev |-> rev[pr]]]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, runs, del, rm, mig, discLeft, addLeft, restarts>>

C2(c) ==
  LET pr == cs[c].pr
      a  == cs[c].acc
      cas == IF Fix("rev") THEN rev[pr] = cs[c].seenRev ELSE grants[pr] = cs[c].seen
      ok == /\ (Brk("noCAS") \/ cas)
            /\ (Fix("live") => (refs[a] /\ ~closing[a] /\ ~connClosing))
            \* Fix rev: an agent@person row is written only while the person is not revoked,
            \* in the same transaction (a revoke that finds no row bumps no revision).
            /\ (Fix("rev") => PersonOK(pr))
  IN /\ cs[c].ph = "read"
     /\ grants' = IF ok THEN [grants EXCEPT ![pr] = a] ELSE grants
     /\ BumpRev
     /\ gGhost' = IF ok THEN [gGhost EXCEPT ![pr] = <<gen, inc[a]>>] ELSE gGhost
     \* An owner connect undoes a cut it saw; a write whose read came before the cut is stale
     \* (the owner never asked to undo that disconnect), so the cut stays and A2Cut flags it.
     /\ cut' = IF ok /\ (pr \in cut => cs[c].wasCut) THEN cut \ {pr} ELSE cut
     /\ cs' = [cs EXCEPT ![c] = IdleConn(cs[c].left - 1)]
     /\ UNCHANGED <<flagsV, refs, closing, connClosing, revoked, vals, hostV,
                    runs, del, rm, mig, discLeft, addLeft, restarts>>

(* Disconnect, or revoke one grant: one transaction. *)
Disconnect(pr) ==
  /\ discLeft > 0 /\ grants[pr] # None
  /\ grants' = [grants EXCEPT ![pr] = None]
  /\ BumpRev
  /\ cut' = cut \cup {pr}
  /\ discLeft' = discLeft - 1
  /\ UNCHANGED <<flagsV, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cs, runs, del, rm, mig, addLeft, restarts>>

(* Person revoke: the existing cascade, one transaction. *)
Revoke ==
  /\ mayRevoke /\ ~revoked
  /\ revoked' = TRUE
  /\ grants' = [grants EXCEPT !["xp"] = None]
  /\ BumpRev
  /\ cut' = cut \cup {"xp"}
  /\ UNCHANGED <<flagsV, refs, closing, connClosing, vals, hostV,
                 gGhost, cs, runs, del, rm, mig, discLeft, addLeft, restarts>>

(* The revoke ends that person's runs: a separate, later step. *)
RunKill(r) ==
  /\ revoked /\ IsPerson(runs[r].pr)
  /\ runs[r].ph \in {"listed", "execd", "vals", "running"}
  /\ runs' = [runs EXCEPT ![r] = DoneRun]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

---------------------------------------------------------------------------
(* Run start.  s1 mcp-config reads the mirror file and the grants.         *)
S1(r, pr) ==
  /\ runs[r].ph = "idle" /\ installed /\ grants[pr] # None /\ PersonOK(pr)
  /\ OwnsAcct(pr)
  /\ runs' = [runs EXCEPT ![r] = [IdleRun EXCEPT !.ph = "listed", !.pr = pr,
                 !.mode = IF mirrorNew THEN "new" ELSE "old", !.prof = grants[pr]]]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* s2a: kith-auth exec's core read: the grant again, person not revoked,   *)
(* the profile refs.  held/seen are ghosts computed from state.            *)
S2a(r) ==
  LET pr == runs[r].pr
      g  == IF Brk("noReread") THEN runs[r].prof ELSE grants[pr]
      ok == g # None /\ PersonOK(pr) /\ refs[g]
  IN /\ runs[r].ph = "listed"
     /\ runs' = [runs EXCEPT ![r] =
           IF ok THEN [runs[r] EXCEPT !.ph = "execd", !.prof = g,
                                      !.held = HeldNow(pr, g), !.seen = inc[g]]
           ELSE DoneRun]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* s2b (key, new command): exec reads the account's Keychain items.        *)
(* Fix incRefs: refs name one incarnation, so it reads only that one.      *)
S2b(r) ==
  LET v  == NewVals(runs[r].prof)
      ok == v # 0 /\ (Fix("incRefs") => v = runs[r].seen)
  IN /\ Kind = "key" /\ runs[r].ph = "execd" /\ runs[r].mode = "new"
     /\ runs' = [runs EXCEPT ![r] =
           IF ok THEN [runs[r] EXCEPT !.ph = "vals", !.vinc = v, !.vchk = TRUE]
           ELSE DoneRun]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* s3: the server process starts.  Old command (key): the legacy proxy     *)
(* fetches env from connectorRuntime once, now.                            *)
S3(r) ==
  LET pr == runs[r].pr
      g  == grants[pr]
  IN /\ \/ /\ Kind = "key" /\ runs[r].ph = "vals"
           /\ runs' = [runs EXCEPT ![r].ph = "running"]
        \/ /\ Kind = "key" /\ runs[r].ph = "execd" /\ runs[r].mode = "old"
           /\ runs' = [runs EXCEPT ![r] =
                 IF ~OldPathServes(pr) THEN DoneRun
                 ELSE IF ~migrated THEN [runs[r] EXCEPT !.ph = "running", !.vinc = 1]
                 ELSE [runs[r] EXCEPT !.ph = "running", !.prof = g, !.held = HeldNow(pr, g),
                                      !.seen = inc[g], !.vinc = Vals(g), !.vchk = TRUE]]
        \/ /\ Kind = "signin" /\ runs[r].ph = "execd"
           /\ runs' = [runs EXCEPT ![r].ph = "running"]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* h1 (signin): the host's per-call check.  New command: one core read of  *)
(* "holds that account AND person not revoked".  Old command: old path.    *)
H1(r) ==
  LET pr == runs[r].pr
      p  == runs[r].prof
      g  == grants[pr]
  IN /\ Kind = "signin" /\ runs[r].ph = "running" /\ runs[r].call = "none"
     /\ \/ /\ runs[r].mode = "new" /\ Brk("splitRead")
           /\ runs' = [runs EXCEPT ![r].call = "half", ![r].pok = PersonOK(pr)]
        \/ /\ runs[r].mode = "new" /\ ~Brk("splitRead")
           /\ LET ok == Brk("noPerCall") \/ HeldNow(pr, p)
              IN runs' = [runs EXCEPT ![r].call = IF ok THEN "checked" ELSE "refused",
                                      ![r].cprof = p, ![r].cseen = inc[p], ![r].cchk = TRUE]
        \/ /\ runs[r].mode = "old"
           /\ LET ok == OldPathServes(pr)
                  cp == IF ~migrated THEN "host" ELSE g
              IN runs' = [runs EXCEPT ![r].call = IF ok THEN "checked" ELSE "refused",
                                      ![r].cprof = cp, ![r].cseen = IF ok THEN inc[cp] ELSE 0,
                                      ![r].cchk = migrated]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* Broken "splitRead" only: the grant is read in a second, later read. *)
H1b(r) ==
  LET pr == runs[r].pr
      p  == runs[r].prof
      ok == runs[r].pok /\ grants[pr] = p
  IN /\ runs[r].call = "half"
     /\ runs' = [runs EXCEPT ![r].call = IF ok THEN "checked" ELSE "refused",
                             ![r].cprof = p, ![r].cseen = inc[p], ![r].cchk = TRUE]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

(* h2: the host reads the token / connected account and the call goes out. *)
H2(r) ==
  LET p  == runs[r].cprof
      v  == IF runs[r].mode = "old" THEN Vals(p) ELSE NewVals(p)
      ok == v # 0 /\ ((Fix("incRefs") /\ runs[r].cchk) => v = runs[r].cseen)
  IN /\ runs[r].call = "checked"
     /\ runs' = [runs EXCEPT ![r].call = IF ok THEN "ok" ELSE "failed", ![r].ctok = v]
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

RunEnd(r) ==
  /\ runs[r].ph = "running"
  /\ runs' = [runs EXCEPT ![r] = DoneRun]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, del, rm, mig, discLeft, addLeft, restarts>>

---------------------------------------------------------------------------
(* Delete account: grants first, then Keychain items, core refs, oauth     *)
(* slot.  For a key account the values are the Keychain items (before the  *)
(* refs); for a signin account they are the oauth slot (after the refs).   *)
DelOrder ==
  IF Brk("valsBeforeGrants") THEN <<"v", "g", "r">>
  ELSE IF Kind = "key" \/ Fix("valsFirst") THEN <<"g", "v", "r">>
  ELSE <<"g", "r", "v">>

DoDel(s, a) ==
  /\ grants' = IF s = "g" THEN [pr \in Principals |-> IF grants[pr] = a THEN None ELSE grants[pr]]
               ELSE grants
  /\ BumpRev
  /\ vals' = IF s = "v" THEN [vals EXCEPT ![a] = 0] ELSE vals
  /\ refs' = IF s = "r" THEN [refs EXCEPT ![a] = FALSE] ELSE refs

DStart(a) ==
  /\ del.ph = "idle" /\ mayDelete /\ a \in Named /\ refs[a] /\ installed /\ migrated
  /\ ~(Fix("live") /\ closing[a])
  /\ DoDel(DelOrder[1], a)
  /\ closing' = IF Fix("live") THEN [closing EXCEPT ![a] = TRUE] ELSE closing
  /\ del' = [ph |-> "busy", acc |-> a, inc |-> inc[a], step |-> 2]
  /\ UNCHANGED <<flagsV, connClosing, revoked, hostV, gGhost, cut,
                 cs, runs, rm, mig, discLeft, addLeft, restarts>>

(* Fix live: each later step acts only while its mark is still there.      *)
DStep ==
  LET a      == del.acc
      intact == ~Fix("live") \/ (closing[a] /\ inc[a] = del.inc)
  IN /\ del.ph = "busy"
     /\ IF intact
        THEN /\ DoDel(DelOrder[del.step], a)
             /\ del' = IF del.step = 3 THEN DoneDel ELSE [del EXCEPT !.step = @ + 1]
        ELSE /\ UNCHANGED <<grants, rev, vals, refs>>
             /\ del' = DoneDel
     /\ UNCHANGED <<flagsV, closing, connClosing, revoked, hostV, gGhost, cut,
                    cs, runs, rm, mig, discLeft, addLeft, restarts>>

(* Add account (also: re-make a deleted name).  kith-auth set: values,     *)
(* then refs; fused here (the same split is checked at migration m2).      *)
AddAcc(a) ==
  /\ addLeft > 0 /\ a \in Named /\ installed /\ migrated /\ ~refs[a] /\ inc[a] < MaxInc
  /\ ~(Fix("live") /\ connClosing)
  /\ inc' = [inc EXCEPT ![a] = @ + 1]
  /\ vals' = [vals EXCEPT ![a] = inc[a] + 1]
  /\ refs' = [refs EXCEPT ![a] = TRUE]
  /\ closing' = [closing EXCEPT ![a] = FALSE]
  /\ addLeft' = addLeft - 1
  /\ UNCHANGED <<flagsV, grants, rev, connClosing, revoked, installed, vault, migrated, mirrorNew,
                 gen, gGhost, cut, cs, runs, del, rm, mig, discLeft, restarts>>

---------------------------------------------------------------------------
(* Remove connector: r1 every grant on <id>; r2 every <id>/* account;      *)
(* r3 the catalog row (and vault row, mirror file).  Then maybe reinstall. *)
R1 ==
  /\ rm = "idle" /\ mayRemove /\ installed
  /\ grants' = IF Brk("removeKeepsGrants") THEN grants ELSE [pr \in Principals |-> None]
  /\ BumpRev
  /\ closing' = IF Fix("live") THEN [a \in Accts |-> TRUE] ELSE closing
  /\ connClosing' = (Fix("live") \/ connClosing)
  /\ rm' = "r1"
  /\ UNCHANGED <<flagsV, refs, revoked, vals, hostV, gGhost, cut,
                 cs, runs, del, mig, discLeft, addLeft, restarts>>

R2 ==
  /\ rm = "r1"
  /\ refs' = [a \in Accts |-> FALSE]
  /\ vals' = [a \in Accts |-> 0]
  /\ rm' = "r2"
  /\ UNCHANGED <<flagsV, grants, rev, closing, connClosing, revoked, hostV, gGhost, cut,
                 cs, runs, del, mig, discLeft, addLeft, restarts>>

R3 ==
  /\ rm = "r2"
  /\ installed' = FALSE /\ vault' = FALSE /\ migrated' = FALSE /\ mirrorNew' = FALSE
  /\ rm' = "r3"
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, gen, inc,
                 gGhost, cut, cs, runs, del, mig, discLeft, addLeft, restarts>>

(* Reinstall of the same id: a fresh, already-migrated connector with a    *)
(* new default account.                                                    *)
Reinstall ==
  /\ rm = "r3" /\ ~installed /\ gen = 1 /\ inc["default"] < MaxInc
  /\ gen' = 2
  /\ installed' = TRUE /\ migrated' = TRUE /\ mirrorNew' = TRUE /\ vault' = FALSE
  /\ inc' = [inc EXCEPT !["default"] = @ + 1]
  /\ vals' = [vals EXCEPT !["default"] = inc["default"] + 1]
  /\ refs' = [refs EXCEPT !["default"] = TRUE]
  /\ closing' = [a \in Accts |-> FALSE]
  /\ connClosing' = FALSE
  /\ rm' = "done"
  /\ UNCHANGED <<flagsV, grants, rev, revoked, gGhost, cut, cs, runs, del, mig,
                 discLeft, addLeft, restarts>>

---------------------------------------------------------------------------
(* Migration (section 7.5), resumable from m1.                             *)
MigOrder == IF Brk("refsFirst") THEN <<"refs", "vals">> ELSE <<"vals", "refs">>
MigAbort == Fix("live") /\ connClosing /\ ~refs["default"]
\* Fix migGen: every migration write is keyed to the catalog row's install generation read
\* at m1 (checked in the same step as the write); a stale driver (the row was removed, or
\* removed and reinstalled) stops without writing.
MigStale == Fix("migGen") /\ (~installed \/ gen # mig.gen)
MigTo(ph, todo) == [ph |-> ph, todo |-> todo, gen |-> mig.gen]
MigDone == MigTo("done", {})
\* A stale step: stop, change nothing else.
StaleStop ==
  /\ mig' = MigDone
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, runs, del, rm, discLeft, addLeft, restarts>>
MigStaleStep ==
  /\ mig.ph \in {"m2a", "m2b", "m2c", "m3c", "m3s", "m4"}
  /\ MigStale
  /\ StaleStop

\* m2 halves: copy values into default's Keychain items / slot; create the profile refs.
M2Do(s) ==
  IF s = "vals"
  THEN /\ vals' = [vals EXCEPT !["default"] =
                     IF refs["default"] THEN inc["default"] ELSE inc["default"] + 1]
       /\ UNCHANGED <<inc, refs, closing>>
  ELSE IF refs["default"] THEN UNCHANGED <<inc, refs, closing, vals>>
  ELSE /\ inc' = [inc EXCEPT !["default"] = @ + 1]
       /\ refs' = [refs EXCEPT !["default"] = TRUE]
       /\ closing' = [closing EXCEPT !["default"] = FALSE]
       /\ UNCHANGED vals

M1 ==
  /\ mig.ph = "m1"
  /\ mig' = [ph |-> IF installed /\ vault /\ ~migrated THEN "m2a" ELSE "done", todo |-> {},
             gen |-> gen]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, runs, del, rm, discLeft, addLeft, restarts>>

M2(ph, s, next) ==
  /\ mig.ph = ph
  /\ ~MigStale
  /\ inc["default"] < MaxInc
  /\ IF s = "refs" /\ MigAbort
     THEN /\ mig' = MigDone
          /\ UNCHANGED <<inc, refs, closing, vals>>
     ELSE /\ M2Do(s)
          /\ mig' = [mig EXCEPT !.ph = next]
  /\ UNCHANGED <<flagsV, grants, rev, connClosing, revoked, installed, vault, migrated, mirrorNew,
                 gen, gGhost, cut, cs, runs, del, rm, discLeft, addLeft, restarts>>

M2a == M2("m2a", MigOrder[1], "m2b")
M2b == M2("m2b", MigOrder[2], IF Fix("live") THEN "m2c" ELSE "m3c")

(* Fix live only: retire <id>/host in the core before the sweep, so no new *)
(* host grant can be written after the loop's last read.                   *)
M2c ==
  /\ mig.ph = "m2c"
  /\ ~MigStale
  /\ closing' = [closing EXCEPT !["host"] = TRUE]
  /\ mig' = [mig EXCEPT !.ph = "m3c"]
  /\ UNCHANGED <<flagsV, grants, rev, refs, connClosing, revoked, vals, hostV,
                 gGhost, cut, cs, runs, del, rm, discLeft, addLeft, restarts>>

(* m3 check: its own read: which grants still name <id>/host. *)
M3c ==
  LET T == {pr \in Principals : grants[pr] = "host"}
  IN /\ mig.ph = "m3c"
     /\ ~MigStale
     /\ mig' = IF T = {} THEN MigTo("m4", {}) ELSE MigTo("m3s", T)
     /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                    gGhost, cut, cs, runs, del, rm, discLeft, addLeft, restarts>>

(* m3 re-point: secretGrant ifHave <id>/host -> <id>/default. *)
M3s(pr) ==
  LET ok == /\ (Brk("noCAS") \/ grants[pr] = "host")
            /\ (Fix("live") => (refs["default"] /\ ~closing["default"] /\ ~connClosing))
      rest == mig.todo \ {pr}
  IN /\ mig.ph = "m3s" /\ pr \in mig.todo
     /\ ~MigStale
     /\ grants' = IF ok THEN [grants EXCEPT ![pr] = "default"] ELSE grants
     /\ BumpRev
     /\ gGhost' = IF ok THEN [gGhost EXCEPT ![pr] = <<gen, inc["default"]>>] ELSE gGhost
     /\ mig' = MigTo(IF rest # {} THEN "m3s" ELSE IF Brk("noLoop") THEN "m4" ELSE "m3c", rest)
     /\ UNCHANGED <<flagsV, refs, closing, connClosing, revoked, vals, hostV,
                    cut, cs, runs, del, rm, discLeft, addLeft, restarts>>

(* m4: catalog marks migrated (the old path keys on it), then the mirror   *)
(* rewrites the file from the catalog.  M4Atomic fuses the two.            *)
M4 ==
  /\ mig.ph = "m4"
  /\ ~MigStale
  /\ migrated' = (installed \/ migrated)
  /\ mirrorNew' = IF installed /\ M4Atomic THEN TRUE ELSE mirrorNew
  /\ mig' = MigTo(IF M4Atomic \/ ~installed THEN "done" ELSE "m4b", {})
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals,
                 installed, vault, gen, inc, gGhost, cut, cs, runs, del, rm,
                 discLeft, addLeft, restarts>>

M4b ==
  /\ mig.ph = "m4b"
  /\ mirrorNew' = (installed /\ migrated)
  /\ mig' = MigDone
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals,
                 installed, vault, migrated, gen, inc, gGhost, cut, cs, runs, del, rm,
                 discLeft, addLeft, restarts>>

---------------------------------------------------------------------------
(* Host restart: host memory is lost (migration locals, the app's pending  *)
(* connect, a host-driven delete or remove, in-flight per-call checks).    *)
(* The migration resumes from m1; the mirror refreshes from the catalog.   *)
HostRestart ==
  /\ restarts < MaxRestarts
  /\ restarts' = restarts + 1
  /\ mig' = IF mig.ph = "done" THEN mig ELSE MigTo("m1", {})
  /\ mirrorNew' = (installed /\ migrated)
  /\ cs' = [c \in Procs |-> IF c = "app" THEN IdleConn(cs[c].left) ELSE cs[c]]
  /\ del' = IF del.ph = "busy" THEN DoneDel ELSE del
  /\ rm' = IF rm \in {"r1", "r2"} THEN "dead" ELSE rm
  /\ runs' = [r \in Runs |-> IF runs[r].call \in {"checked", "half"}
                             THEN [runs[r] EXCEPT !.call = "lost"] ELSE runs[r]]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals,
                 installed, vault, migrated, gen, inc, gGhost, cut, discLeft, addLeft>>

(* Core restart: rows survive; requests in flight to the core fail.        *)
CoreRestart ==
  /\ restarts < MaxRestarts
  /\ restarts' = restarts + 1
  /\ cs' = [c \in Procs |-> IdleConn(cs[c].left)]
  /\ runs' = [r \in Runs |-> IF runs[r].ph = "listed" THEN DoneRun ELSE runs[r]]
  /\ UNCHANGED <<flagsV, grants, rev, refs, closing, connClosing, revoked, vals, hostV,
                 gGhost, cut, del, rm, mig, discLeft, addLeft>>

---------------------------------------------------------------------------
Work ==
  \/ \E c \in Procs, pr \in Principals, a \in Accts : C1(c, pr, a)
  \/ \E c \in Procs : C2(c)
  \/ \E pr \in Principals : Disconnect(pr)
  \/ Revoke
  \/ \E r \in Runs, pr \in Principals : S1(r, pr)
  \/ \E r \in Runs : (RunKill(r) \/ S2a(r) \/ S2b(r) \/ S3(r) \/ H1(r) \/ H1b(r)
                      \/ H2(r) \/ RunEnd(r))
  \/ \E a \in Named : (DStart(a) \/ AddAcc(a))
  \/ DStep
  \/ R1 \/ R2 \/ R3 \/ Reinstall
  \/ M1 \/ M2a \/ M2b \/ M2c \/ M3c \/ (\E pr \in Principals : M3s(pr)) \/ M4 \/ M4b
  \/ MigStaleStep

Next == Work \/ HostRestart \/ CoreRestart

Spec == Init /\ [][Next]_vars

\* Quiet: no work step is enabled (restarts are the environment, not work).
Quiet == ~ENABLED Work

---------------------------------------------------------------------------
(* Properties.  "Start" = the step that makes a run's server running.      *)
Starts(r) == runs[r].ph # "running" /\ runs'[r].ph = "running"

\* A1 as worded, read strictly: at the moment the server starts, the grant still holds.
A1Strict == [][\A r \in Runs : Starts(r) => HeldNow(runs[r].pr, runs'[r].prof)]_vars
\* A1 linearised at exec's (last) core read: held then, and the values are that incarnation's.
A1Lin == [][\A r \in Runs : Starts(r) =>
               /\ runs'[r].held
               /\ (runs'[r].vchk => runs'[r].vinc = runs'[r].seen)]_vars

Checks(r) == runs[r].call \in {"none", "half"} /\ runs'[r].call = "checked"
Uses(r)   == runs[r].call = "checked" /\ runs'[r].call = "ok"

\* A2 strict: a checked-path call that succeeds still holds the grant when it goes out.
A2Strict == [][\A r \in Runs : (Uses(r) /\ runs[r].cchk) =>
                  HeldNow(runs[r].pr, runs[r].cprof)]_vars
\* A2 linearised at the check: the check passes only if, at that read, the principal holds
\* the account, the person is not revoked, no disconnect/revoke has been undone behind the
\* owner's back; and the token used is that incarnation's.
A2Lin == [][\A r \in Runs :
              /\ (Checks(r) /\ runs'[r].cchk) =>
                    (HeldNow(runs[r].pr, runs'[r].cprof) /\ runs[r].pr \notin cut)
              /\ (Uses(r) /\ runs[r].cchk) => runs'[r].ctok = runs[r].cseen]_vars
\* A2's base: a disconnect or revoke is undone only by a fresh owner connect (C2 clears cut);
\* never by the migration's re-point or a stale connect.
A2Cut == \A pr \in cut : grants[pr] = None
\* A2 over every host-made call, legacy old path included.
A2All == [][\A r \in Runs : Checks(r) =>
              (HeldNow(runs[r].pr, runs'[r].cprof) /\ runs[r].pr \notin cut)]_vars

\* A3: every live grant of an installed connector has a path that serves it ...
A3Path == installed => \A pr \in Principals :
            (grants[pr] # None /\ PersonOK(pr)) =>
              IF mirrorNew THEN NewVals(grants[pr]) # 0 ELSE OldPathServes(pr)
\* ... no grant points at an account with no values ...
A3Vals == installed => \A pr \in Principals :
            grants[pr] \in Named => vals[grants[pr]] # 0
\* ... and no start or call fails for lack of a path while its principal still holds the
\* grant it started with (or the default that m3 re-pointed its host grant to).
Entitled(pr, a) == installed /\ PersonOK(pr) /\ OwnsAcct(pr) /\ a # None /\
                   (grants[pr] = a \/ (a = "host" /\ grants[pr] = "default" /\ gen = 1))
\* (gen = 1: <id>/host exists only in the first install; after a reinstall a fresh default
\*  grant is not the re-pointed host grant, so an old run's failed call is not dark.)
DarkStep == \E r \in Runs :
  \/ /\ runs[r].ph \in {"execd", "vals"} /\ runs'[r].ph = "done"
     /\ Entitled(runs[r].pr, runs[r].prof) /\ inc[runs[r].prof] = runs[r].seen
  \/ /\ runs[r].call \in {"none", "half"} /\ runs'[r].call = "refused"
     /\ Entitled(runs[r].pr, runs[r].prof)
  \/ /\ runs[r].call = "checked" /\ runs'[r].call = "failed" /\ runs'[r].ctok = 0
     /\ Entitled(runs[r].pr, runs[r].cprof)
A3Run == [][~DarkStep]_vars

\* A4: no grant outlives its account or its connector.
A4 == \A pr \in Principals : grants[pr] # None => (installed /\ refs[grants[pr]])
\* A5: a grant belongs to the current connector and account incarnation ...
A5 == \A pr \in Principals : (grants[pr] # None /\ refs[grants[pr]]) =>
        gGhost[pr] = <<gen, inc[grants[pr]]>>
\* ... and a reinstall or a (re-)made account starts with no agents.
A5Act == [][ /\ (gen' # gen => \A pr \in Principals : grants'[pr] = None)
             /\ \A a \in Named : (inc'[a] # inc[a] => \A pr \in Principals : grants'[pr] # a)
           ]_vars

\* Once quiet, a migration that was chosen and not cut short by a remove has finished.
QuietMig == (Quiet /\ mayMigrate /\ gen = 1 /\ installed /\ rm = "idle") => (migrated /\ mirrorNew)

\* Witnesses (expected to be violated: they show the optional paths are reachable).
WitQuietAll    == ~(Quiet /\ migrated /\ revoked /\ del.ph = "done" /\ addLeft = 0)
WitReinstall   == ~(Quiet /\ gen = 2 /\ \E pr \in Principals : grants[pr] # None)
WitNewCallOk   == ~(\E r \in Runs : runs[r].mode = "new" /\ runs[r].call = "ok")
WitNewKeyStart == ~(\E r \in Runs : runs[r].mode = "new" /\ runs[r].ph = "running" /\ runs[r].vchk)
=============================================================================
