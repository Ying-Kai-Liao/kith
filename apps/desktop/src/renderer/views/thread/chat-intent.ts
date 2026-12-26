import type { Bot, Entry } from '../../../shared/models.ts'

export function suggestedAgents(bots: Bot[]) {
  return bots.filter((b) => b.kind !== 'group' && !b.botGuest && !b.needsKithAgent && !b.builtin)
}

// The host checks the id against the running turn again. A stale correction must never stop a newer request.
export function correctionTarget(entries: Entry[], thread: string | null) {
  return entries.findLast((e) => e.kind === 'user' && e.data.status === 'sent' &&
    (e.data.task && !e.threadId ? e.id : e.threadId ?? null) === thread)?.id ?? null
}
