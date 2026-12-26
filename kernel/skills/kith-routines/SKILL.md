---
name: kith-routines
description: Setting up, listing or removing a routine, a job that runs on its own on a schedule (a reminder, a daily report, a recurring check).
---
# Routines

`<kernel>` below is the kernel folder this skill sits in (two levels up): the same path your protocol writes before `bin/`.

For the owner, a routine (a job that runs on its own on a schedule) is Kith's. Never point the user at another app's
automations.

- Use the `routine_add`, `routines` and `routine_remove` tools when your run has them.
- Else `<kernel>/bin/kith schedule add <your agent name> "CRON" "task"`; `<kernel>/bin/kith schedule ls` lists,
  `<kernel>/bin/kith schedule rm <agent> <id>` removes.
- Write the task so it stands alone: each run starts without this conversation.
- A scheduled check that finds a bug and gets it fixed: `kith-health-chain`.
