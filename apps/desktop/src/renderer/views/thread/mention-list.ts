// The row of names over the box in a group with people: who is in it, in what order, what typing keeps, and what a pick
// writes. Pure; a mention is only text, so nothing about it is sent to the host.
import type { Entry } from '../../../shared/models.ts'
import { personPost, type Viewer } from './person-post.ts'

export interface MentionPerson {
  /** The person's id or key; null for the owner, and for someone an older host sent no key for. */
  person: string | null
  name: string
  you: boolean
  role: string
}

export type MentionChoice<A> = { kind: 'person'; id: string; name: string; person: MentionPerson } | { kind: 'agent'; id: string; name: string; agent: A }

/** What stands in for a name nobody has. */
const UNNAMED = new Set(['', 'A guest', 'The owner', 'You'])

const folded = (text: string) => text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase()

/**
 * The "@" being typed at the end of `before`, and what follows it; null where no list opens. The sign opens it anywhere
 * `mentionParts` would mark a name (so straight after Chinese, not inside an address), in either width.
 */
export function mentionQuery(before: string): { at: number; query: string } | null {
  const at = Math.max(before.lastIndexOf('@'), before.lastIndexOf('＠'))
  if (at < 0 || /[\w.]/.test(before[at - 1] ?? '')) return null
  const query = before.slice(at + 1)
  return /\n/.test(query) || query.length > 24 ? null : { at, query }
}

/**
 * The start of any part of the name, big or small letters and accents alike. Chinese has no spaces between parts, so a
 * query with Chinese in it matches anywhere.
 */
export function matchesName(name: string, query: string): boolean {
  const full = folded(name)
  const wanted = folded(query)
  if (/\p{Script=Han}/u.test(wanted)) return full.includes(wanted)
  if (full.startsWith(wanted)) return true
  return [...full.matchAll(/[\s\-'’._]+/g)].some((gap) => full.slice(gap.index + gap[0].length).startsWith(wanted))
}

/**
 * Whether "@Name" would start one of these agents: the host's own rule (serve/host/src/chat/group.rs, `handles` and
 * `mentions`), where an agent answers to its full name, its name without spaces and its first word.
 */
export function wakesAgent(name: string, agents: readonly string[]): boolean {
  const said = `@${name}`.toLowerCase()
  return agents.some((agent) => {
    const lower = agent.trim().toLowerCase()
    const words = lower.split(/\s+/)
    return [lower, words.join(''), words[0]!].some((handle) => {
      if (!handle) return false
      const needle = `@${handle}`
      for (let at = said.indexOf(needle); at >= 0; at = said.indexOf(needle, at + 1)) {
        if (!/[a-z0-9_]/i.test(said[at + needle.length] ?? '')) return true
      }
      return false
    })
  })
}

/** What a picked person leaves in the box: without the "@" where it would start an agent. */
export const personMention = (name: string, agents: readonly string[]) => `${wakesAgent(name, agents) ? name : `@${name}`} `

/** When each person ('' is the owner) and each agent (by id) last wrote. */
function lastWrote(entries: readonly Entry[], viewer: Viewer) {
  const people = new Map<string, number>()
  const agents = new Map<string, number>()
  for (const e of entries) {
    const post = e.kind === 'user' ? personPost(e, viewer) : null
    const [map, key] = post ? [people, post.person ?? ''] : [agents, e.kind === 'agent' ? e.data.author : undefined]
    if (key !== undefined) map.set(key, Math.max(map.get(key) ?? 0, e.createdAt))
  }
  return { people, agents }
}

/**
 * Whoever wrote last first; then those who haven't written, people before agents, each in the members' order. Never the
 * reader, never someone without a name.
 */
export function mentionChoices<A extends { id: string; name: string }>({ people, agents, entries, viewer, query }: {
  people: readonly MentionPerson[]
  agents: readonly A[]
  entries: readonly Entry[]
  viewer: Viewer
  query: string
}): MentionChoice<A>[] {
  const wrote = lastWrote(entries, viewer)
  const all: { choice: MentionChoice<A>; at: number }[] = [
    ...people.flatMap((p, i) => {
      if (p.you || UNNAMED.has(p.name)) return []
      // Someone with no key who isn't the owner has no lines that can be told apart.
      const key = p.person ?? (p.role === 'Owner' ? '' : null)
      return [{ choice: { kind: 'person' as const, id: `person:${p.person ?? i}`, name: p.name, person: p }, at: key === null ? 0 : (wrote.people.get(key) ?? 0) }]
    }),
    ...agents.map((agent) => ({ choice: { kind: 'agent' as const, id: agent.id, name: agent.name, agent }, at: wrote.agents.get(agent.id) ?? 0 })),
  ]
  // The sort is stable, so ties (nobody wrote) keep people first and the members' order.
  return all.filter((c) => matchesName(c.choice.name, query)).sort((a, b) => b.at - a.at).map((c) => c.choice)
}

/**
 * The list's keys, with the caret at the end of the box: arrows move, Return or Tab picks, Escape closes. Left is the
 * caret's until the highlight has moved, and a Return after a space sends, as the name is finished.
 */
export function mentionKey(key: string, { index, count, query, atEnd }: { index: number; count: number; query: string; atEnd: boolean }): { kind: 'move'; index: number } | { kind: 'pick' } | { kind: 'close' } | null {
  if (!count) return null
  if (key === 'Escape') return { kind: 'close' }
  if (key === 'Tab' || (key === 'Enter' && !/\s$/.test(query))) return { kind: 'pick' }
  const step = key === 'ArrowDown' || (key === 'ArrowRight' && atEnd) ? 1 : key === 'ArrowUp' || (key === 'ArrowLeft' && atEnd && index > 0) ? -1 : 0
  return step ? { kind: 'move', index: (index + step + count) % count } : null
}
