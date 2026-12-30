import type { Entry } from '../../../shared/models.ts'
import { UNNAMED_PERSON } from '../../../shared/person-name.ts'

/** Someone other than Kai who prompted a user message; `name` is the job (schedule), the agent's id or the person. */
export interface Prompter {
  kind: 'manager' | 'schedule' | 'agent' | 'person'
  name?: string
}

export type PromptedBy = { by: 'mine' } | { by: 'other'; who: Prompter } | { by: 'unknown' }

const SCHEDULED = /^scheduled:\s*(.+)$/i

/**
 * Who prompted a user entry: Kai himself (the app, a terminal at his Mac), someone else, or unknown (old data). An
 * entry from before the host stamped `prompter` falls back on its thread's `originLabel` ("scheduled: <job>").
 */
export function classifyPrompt(e: Entry): PromptedBy {
  const p = e.data.prompter
  if (p?.kind) {
    if (p.kind === 'app' || p.kind === 'terminal') return { by: 'mine' }
    const kind = (['manager', 'schedule', 'agent'].includes(p.kind) ? p.kind : 'person') as Prompter['kind']
    return { by: 'other', who: { kind, name: p.name } }
  }
  const job = SCHEDULED.exec(e.data.thread?.originLabel?.trim() ?? '')?.[1]
  return job ? { by: 'other', who: { kind: 'schedule', name: job.trim() } } : { by: 'unknown' }
}

/** Who prompted a user message, for the fold. */
export function promptedBy(e: Entry): 'mine' | 'other' | 'unknown' {
  return classifyPrompt(e).by
}

/** Who started a message that is not Kai's, in words: an agent or a person by the name looked up (`known`; `who.name` is their id), a schedule by its job. */
export function prompterWords(who: Prompter, known?: string): string {
  if (who.kind === 'agent') return known || 'Another agent'
  if (who.kind === 'schedule') return who.name || 'A schedule'
  if (who.kind === 'manager') return 'A flow manager'
  return known || UNNAMED_PERSON
}

/** The words of a wake notice (host `cards/resume.rs`, its "[kith wake <run>] " head already stripped). */
const WAKE_TEXT = [/; go on\.$/, /^\d+ things happened while this session was idle:/, /Use it through kith-auth exec; never print it\.$/, /^\[kith wake /]

/**
 * A wake-up: the notice the host writes when cards or messages woke an idle session. The host has no wake marker, so it
 * is matched on its text, and only as a plain info notice (text and style, nothing structured): other plain info notices
 * ("Stopped.", limit warnings) are for Kai. A host `wake: true` field would be the robust fix.
 */
export function isWake(e: Entry): boolean {
  if (e.kind !== 'notice') return false
  const d = e.data
  if (d.style !== undefined && d.style !== 'info') return false
  if (!Object.keys(d).every((k) => k === 'text' || k === 'style')) return false
  const text = (d.text ?? '').trim()
  return WAKE_TEXT.some((re) => re.test(text))
}
