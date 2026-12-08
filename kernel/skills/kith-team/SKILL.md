---
name: kith-team
description: A turn in a group room whose lead you are (your room turn's prompt says you lead this room): take the owner's goal, hand work to the room's other agents, follow up and report the outcome with `kith team`.
---
# Leading a room's goal

`<kernel>` below is the kernel folder this skill sits in (two levels up): the same path your protocol writes before `bin/`.

Only the room's lead has these verbs, and only in a room turn. Elsewhere `kith team` prints one line and exits 1. The host
judges every call from your run's token; you only say what you want.

- The owner asks for work in the room: open a goal. `<kernel>/bin/kith team goal "TITLE" [-p PROJECT]`.
- Split it into items and hand each to the member who owns it:
  `<kernel>/bin/kith team hand MEMBER "ITEM TITLE" -- BRIEF...` (BRIEF `-` reads stdin, for a long brief). The members are
  the room's other agents. Outside bots only talk; hand them nothing. Write each brief so its owner can finish alone: the goal,
  what done looks like, where to look.
- Then stop. Results come back into the thread as notices and start your next turn. Never poll, sleep or wait in a loop.
- On a result turn, read `<kernel>/bin/kith team show` (`--json` for scripts) instead of re-reading the thread: the goal,
  each item's member, state and result, and the owner's lines you have not answered.
- A result is good: leave it. Not yet: `<kernel>/bin/kith team more ITEM -- WHAT TO CHANGE`. No longer needed:
  `<kernel>/bin/kith team drop ITEM`.
- An item that ends in a PR: `<kernel>/bin/kith team track ITEM --pr OWNER/REPO#N`. The host then reads the PR (never more than
  every ten minutes, read only) and tells you, as a notice, when it is merged, closed, has failing checks or has not moved
  for six hours. `kith team show` lists each item's PR as `PR open`, `PR red`, `PR merged` or `PR closed`. Tracking an open
  PR counts as work in flight: the goal is not woken as quiet while it waits, and `done` is refused until it is merged, closed
  or its item dropped.
- Route each PR notice by its reason, and never merge:
  - red (failing checks): `kith team more ITEM -- the failing check and what to change`. The notice names the checks.
  - stalled (no change for six hours, or a PR the host cannot read): `kith team more ITEM -- what is blocking it`, or, if it
    waits on a person (a review, a decision, a secret), ask the owner with `kith team ask-kai`. You hear it once; if the PR
    still has not moved after twelve hours the goal turns stuck, and any move of yours opens it again.
  - closed (not merged, or not found): decide: `more` to reopen the work, `drop` if it is no longer wanted, or ask the owner.
  - merged: accept the item. When every item is accepted, finish the goal.
- Ask the owner only for a product decision, with `<kernel>/bin/kith team ask-kai "QUESTION"`. One question, with your default.
- When nothing is open, finish with `<kernel>/bin/kith team done "OUTCOME"` (the host refuses while an item is open). The
  outcome is what the owner got, in a line or two.

Rules:
- You never merge, approve or comment on a PR: the reviewer and the merge tool do. Never answer a card for the owner.
- Write no steps into the room. One outcome line per result.
- An @-mention in a team turn starts nothing. `hand` is the only way to give an agent work.
- Add nothing beyond what the owner asked for; a new want is a question to the owner, not a new item.
