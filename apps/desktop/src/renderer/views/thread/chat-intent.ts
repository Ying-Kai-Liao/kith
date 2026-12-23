import type { Bot, Entry } from '../../../shared/models.ts'

export type Intent = 'Ask' | 'Plan' | 'Team'

// These are visible instructions for the agent. They do not change access or grant permission.
export const instructions = {
  Ask: '',
  Plan: 'Propose a plan first. Do not execute it or change files. Wait for my approval.',
  Team: 'Propose a team for this goal. Include a lead, roles, dependencies and how to verify the result. Wait for my approval before delegating or making changes.',
}
export function intentText(intent: Intent, text: string) {
  return intent === 'Ask' || !text.trim() ? text : instructions[intent] + '\n\n' + text
}

export function suggestedAgents(bots: Bot[]) {
  return bots.filter((b) => b.kind !== 'group' && !b.botGuest && !b.needsKithAgent && !b.builtin)
}

// The host checks the id against the running turn again. A stale correction must never stop a newer request.
export function correctionTarget(entries: Entry[], thread: string | null) {
  return entries.findLast((e) => e.kind === 'user' && e.data.status === 'sent' &&
    (e.data.task && !e.threadId ? e.id : e.threadId ?? null) === thread)?.id ?? null
}
