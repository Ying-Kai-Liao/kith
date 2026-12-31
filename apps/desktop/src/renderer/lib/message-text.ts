// A person's message as it is drawn: the quoted line it replies to, and the people it @'s. Pure.
import type { Entry } from '@shared/models'
import { findLinks } from '../../shared/links.ts'
import { quoteOf } from '../views/thread/reply-quote.ts'

/** `withQuote` backwards: the "> " line a reply starts with, apart from what was written. */
export function splitQuote(text: string): { quote: string | null; body: string } {
  const m = /^> (.*)\n\n([\s\S]*)$/.exec(text)
  return m ? { quote: m[1]!, body: m[2]! } : { quote: null, body: text }
}

/** The newest earlier message the quoted line came from, to name its writer. */
export function quotedEntry(entries: readonly Entry[], before: Entry, quote: string): Entry | undefined {
  const at = entries.findIndex((e) => e.id === before.id)
  return entries.slice(0, Math.max(at, 0)).reverse().find((e) => (e.kind === 'user' || e.kind === 'agent') && quoteOf(e.data.text) === quote)
}

export interface Part {
  text: string
  /** `you` when it is the reader. */
  mention?: 'other' | 'you'
}

/** The text cut at every "@Name" of someone in the group, the longest name first. */
export function mentionParts(text: string, people: readonly { name: string; you: boolean }[]): Part[] {
  const named = people.filter((p) => p.name && p.name !== 'A guest' && p.name !== 'The owner' && p.name !== 'You').sort((a, b) => b.name.length - a.name.length)
  const parts: Part[] = []
  let from = 0
  for (let at = text.indexOf('@'); at >= 0; at = text.indexOf('@', at + 1)) {
    // Not the middle of an address, and not a longer word that only starts like a name.
    if (at < from || /[\w.]/.test(text[at - 1] ?? '')) continue
    const who = named.find((p) => text.startsWith(p.name, at + 1) && !/[A-Za-z0-9_-]/.test(text[at + 1 + p.name.length] ?? ''))
    if (!who) continue
    if (at > from) parts.push({ text: text.slice(from, at) })
    from = at + 1 + who.name.length
    parts.push({ text: text.slice(at, from), mention: who.you ? 'you' : 'other' })
  }
  if (from < text.length) parts.push({ text: text.slice(from) })
  return parts
}

/** A person's words cut into plain text, mentions and web links. An "@" inside an address is part of it, not a mention. */
export function bodyParts(text: string, people: readonly { name: string; you: boolean }[]): (Part & { href?: string })[] {
  const parts: (Part & { href?: string })[] = []
  let from = 0
  for (const link of findLinks(text)) {
    parts.push(...mentionParts(text.slice(from, link.start), people), { text: link.text, href: link.href })
    from = link.start + link.text.length
  }
  return [...parts, ...mentionParts(text.slice(from), people)]
}
