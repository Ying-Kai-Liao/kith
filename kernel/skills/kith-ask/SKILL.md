---
name: kith-ask
description: Asking another agent for help, handing code changes to coder, writing a brief or an answer to another agent, or keeping what came back.
---
# Asking another agent

`<kernel>` below is the kernel folder this skill sits in (two levels up): the same path your protocol writes before `bin/`.

## Who and how
- The agent the task came in on owns it, and gives the final answer. `<kernel>/bin/kith-who <words>` names the
  specialist for another lane. Call it as a helper (`kith:<name>`) with the facts it needs, and check what it returns.
- **Code changes are coder's** unless the user asked you to make them yourself:
  `<kernel>/bin/kith ask --bg coder -p <ID> "what, where, acceptance"`, then `--wait <id>` for the answer and
  `--to <id> "…"` for a follow-up. Pass its PR link on. No coder: hand the change back to the user. Never start flow
  yourself.
- A run that can't reach Kith from Bash uses the `ask_agent` tool instead.
- Asking an agent that works with full access may need the owner's OK on a card.

## The brief and the answer
- A brief carries **findings only**: what you saw, in a few lines. Never raw logs, env dumps, keys or personal data;
  the agent you ask reads its own logs with its own grants.
- An answer is sized to the brief (findings, redacted), not a dump.
- Memory is the caller's own lane: record "devops: <finding> (asked <date>)", a dated fact, never the logs.
- A scheduled check that finds a bug runs as a chain, one bug one PR one call: `<kernel>/bin/kith-chain` (skill
  `kith-health-chain`).
