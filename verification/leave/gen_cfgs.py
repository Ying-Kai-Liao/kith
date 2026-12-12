#!/usr/bin/env python3
"""Writes the TLC configs for PeopleShareLeave.tla into cfgs/. Run: python3 -I gen_cfgs.py

Bound sets (one per run, the full set at once does not finish):
  A  2 invites, 1 leave, 1 end, 1 undo, no fresh re-add   (leave, owner end/undo, share again)
  B  1 invite, 1 leave, 2 ends, 2 undos, 1 fresh re-add   (leave against end/undo/fresh re-live)
  C  2 invites, 2 leaves, 1 end, no undo, no fresh        (two leaves, late copies)
  E  1 invite, 1 leave, Eve acts                          (the earlier attacker, leave on)
"""
import os

here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "cfgs")

BASE = dict(
    Agents="{a1}", MaxResets=0, MaxEnds=1, MaxUndos=1, MaxFresh=0, MaxInv=2, MaxEpoch=4, MaxLeaves=1,
    IgnoreEnder="FALSE", UndoEither="FALSE", NoInsertCode="FALSE", BearerToken="FALSE",
    IgnoreMadeBase="FALSE", SkipFresh="FALSE", PullSplit=0, FreshKeepsBase="FALSE",
    ReopenAnyBase="FALSE", ShareIgnoresLive="FALSE", UndoAnyCut="FALSE",
    LeaveAsCut="FALSE", LeaveKeepsInvites="FALSE", AcceptReuse="FALSE", NoLeftList="FALSE",
    LeaveUnnamed="FALSE", WithEve="FALSE",
)
SET_A = dict()
SET_B = dict(MaxInv=1, MaxEnds=2, MaxUndos=2, MaxFresh=1)
SET_C = dict(MaxLeaves=2, MaxUndos=0)
SET_E = dict(MaxInv=1, WithEve="TRUE")

OLD = "INVARIANT P3\nINVARIANT P4\nINVARIANT P5\nINVARIANT P6\nINVARIANT P7\nINVARIANT P8\nPROPERTY P1\nPROPERTY P2\n"
LEAVE = "INVARIANT L1\nINVARIANT L2\nINVARIANT L3\nINVARIANT L4\nINVARIANT L5\n"


def cfg(name, *overs, checks=OLD + LEAVE):
    d = dict(BASE)
    for o in overs:
        d.update(o)
    lines = [f"\\* {name}", "SPECIFICATION Spec", "CONSTANTS"]
    lines += [f"  {k} = {v}" for k, v in d.items()]
    with open(os.path.join(here, name + ".cfg"), "w") as f:
        f.write("\n".join(lines) + "\n" + checks)


# the design, four bound sets
cfg("design_a", SET_A)
cfg("design_b", SET_B)
cfg("design_c", SET_C)
cfg("design_e", SET_E)
# broken variants (each must fail the property it protects)
cfg("b1_leaveascut", SET_B, dict(LeaveAsCut="TRUE"), checks="INVARIANT L3\n")
cfg("b2_keepinvites", SET_A, dict(LeaveKeepsInvites="TRUE"), checks="INVARIANT L4\n")
cfg("b3_acceptreuse", SET_B, dict(AcceptReuse="TRUE"), checks="INVARIANT L3\n")
cfg("b4_noleftlist", SET_A, dict(NoLeftList="TRUE"), checks="INVARIANT L1\nINVARIANT L2\n")
cfg("b5_unnamed", SET_C, dict(LeaveUnnamed="TRUE"), checks="INVARIANT L5\n")
cfg("b6_split1", SET_A, dict(PullSplit=1), checks="INVARIANT L1\nINVARIANT L2\n")
cfg("b6_split2", SET_A, dict(PullSplit=2), checks="INVARIANT L1\nINVARIANT L2\n")
# sanity witnesses (each must be violated)
cfg("sanity_NoLeftForgot", SET_A, checks="INVARIANT NoLeftForgot\n")
cfg("sanity_NoUseAfterLeave", SET_A, checks="INVARIANT NoUseAfterLeave\n")
cfg("sanity_NoLeftCut", SET_A, checks="INVARIANT NoLeftCut\n")
