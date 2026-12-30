import type { Contact } from '../../shared/cloud-contract.gen.ts'
import { calledName, contactName, sentenceName } from '../../shared/person-name.ts'
import { addedBackLine, addedYouLine, believed, foldShares, namelessAddedText, youAddedLine, type ShareCard, type ShareLine } from '../../shared/people-share.ts'
import { isSystem, type StoredItem, type StoredMessage, type StoredSystem } from './person-chat-history.ts'

/**
 * What the person-chat screens show, as plain data (designer's person-chat-4a spec.md: copy §3-§4, layout §3). No
 * pronouns in any string: the name, "you", or nothing. Someone with no name is "No name yet" as a title and "this person"
 * inside a line.
 */

/** The cloud's ct limit is 64 KiB; 4,000 characters is at most 16 KB of UTF-8 plus the envelope. */
export const MAX_CHARS = 4000
export const COUNTER_FROM = 3800
export const NO_BOX_LINE = 'Open Kith on your phone to chat'
export const STORAGE_LINE = 'This browser keeps its own copy. Clearing site data removes it.'
export const OLDER_LINE = "Messages from before you used Kith in this browser aren't here."
export const ENCRYPTED_LINE = "Messages here are encrypted end to end. The cloud passes them on but can't read them."
export const READ_ONLY_LINE = "You can still read this chat, but you can't reply."
export const deleteChatMessage = (c: Contact) => `It's removed from this browser. ${sentenceName(calledOf(c))}'s copy stays with ${calledOf(c)}.`

export const nameOf = (c: Contact) => contactName(c)
/** `nameOf` inside a sentence. */
export const calledOf = (c: Contact) => calledName(nameOf(c))

export const removeChatDialog = (c: Contact) => ({
  title: `Remove ${calledOf(c)}?`,
  message: `${sentenceName(calledOf(c))} can't use your agents or message you. Messages already on ${calledOf(c)}'s devices stay there.`,
  failed: `Couldn't remove ${calledOf(c)}. Check your connection and try again.`,
})

export const counterText = (length: number): string | null => (length >= COUNTER_FROM ? `${Math.max(0, MAX_CHARS - length)} left` : null)
export const canSend = (text: string) => text.trim().length > 0 && text.length <= MAX_CHARS

const PLATFORMS: Record<string, string> = { ios: 'iPhone', macos: 'Mac', windows: 'Windows PC', web: 'Web browser', linux: 'Linux PC', android: 'Android phone' }
export const platformName = (p: string | undefined) => (p && PLATFORMS[p]) || 'device'

export function systemText(s: StoredSystem, c: Contact): string {
  const name = sentenceName(calledOf(c))
  switch (s.system) {
    case 'removedByMe':
      return `You removed ${calledOf(c)}`
    case 'removedByThem':
      return `${name} removed you`
    case 'removedBySystem':
      return 'This chat has ended'
    case 'addedBack':
      return addedBackLine(nameOf(c), c.role === 'inviter')
    case 'newDevice':
      return `${name} added a new device: ${platformName(s.platform)}`
    case 'newComputer':
      return `${name} added a computer: ${platformName(s.platform)}`
  }
}

export function failureCaption(m: StoredMessage, c: Contact): string {
  if (m.failure !== 'removed') return 'Not sent · Retry'
  if (c.endedBy === 'system') return 'Not sent · This chat has ended'
  const name = sentenceName(calledOf(c))
  return c.endedBy === 'me' ? `Not sent · ${name} was removed` : `Not sent · ${name} removed you`
}

export type ComposerMode =
  /** Live (or paused: messages are accepted while paused). */
  | { kind: 'compose' }
  /** The other person removed this one: read-only, with Delete. */
  | { kind: 'readOnly'; text: string }
  /** This person ended it from the web. Undo is native only, so the bar names no action. */
  | { kind: 'removedByMe'; text: string }

export function composerMode(c: Contact): ComposerMode {
  if (c.live) return { kind: 'compose' }
  if (c.endedBy === 'me') return { kind: 'removedByMe', text: `${sentenceName(calledOf(c))} can't message you.` }
  return { kind: 'readOnly', text: READ_ONLY_LINE }
}

// ---- time ----

// English only: the web client has no other language, and a fixed locale keeps "Wed" out of a device-locale mix.
const LOCALE = 'en'
const startOfDay = (ms: number) => new Date(new Date(ms).setHours(0, 0, 0, 0)).getTime()
const DAY = 86_400_000

export function dayLabel(ts: number, now: number): string {
  const days = Math.round((startOfDay(now) - startOfDay(ts)) / DAY)
  if (days <= 0) return 'Today'
  if (days === 1) return 'Yesterday'
  if (days <= 6) return new Intl.DateTimeFormat(LOCALE, { weekday: 'long' }).format(ts)
  const sameYear = new Date(ts).getFullYear() === new Date(now).getFullYear()
  return new Intl.DateTimeFormat(LOCALE, sameYear ? { day: 'numeric', month: 'short' } : { day: 'numeric', month: 'short', year: 'numeric' }).format(ts)
}

export function rowTime(ts: number, now: number): string {
  const days = Math.round((startOfDay(now) - startOfDay(ts)) / DAY)
  if (days <= 0) return new Intl.DateTimeFormat(LOCALE, { hour: 'numeric', minute: '2-digit', hour12: false }).format(ts)
  if (days <= 6) return new Intl.DateTimeFormat(LOCALE, { weekday: 'short' }).format(ts)
  return dayLabel(ts, now)
}

// ---- the thread ----

const RUN_MS = 2 * 60_000

export type ThreadEntry =
  | { kind: 'day'; key: string; label: string }
  | { kind: 'system'; key: string; text: string }
  /** One share, drawn as a card. `mine` is the owner's side (the account that shared it is this one). */
  | { kind: 'card'; key: string; card: ShareCard; mine: boolean }
  | { kind: 'message'; key: string; message: StoredMessage; tight: boolean; caption: Caption | null }

export type Caption = { kind: 'sending' } | { kind: 'waiting' } | { kind: 'sent' } | { kind: 'failed'; text: string; retry: boolean }

export function threadEntries(items: readonly StoredItem[], c: Contact, now: number, me: string | null = null): ThreadEntry[] {
  const messages = items.filter((i): i is StoredMessage => !isSystem(i))
  // Share events fold into one card per share; what is not believed stays an ordinary message with its fallback text.
  const lines: ShareLine[] = messages.flatMap((m) => (m.share && m.sealer ? [{ msgId: m.msgId, ts: m.ts, order: m.at, sealer: m.sealer, event: m.share, text: m.text }] : []))
  const { cards, items: shared } = foldShares(lines)
  const newest = messages[messages.length - 1]
  const out: ThreadEntry[] = []
  let lastDay = ''
  let prev: StoredMessage | null = null
  for (const item of items) {
    const label = dayLabel(item.ts, now)
    const day = new Date(item.ts).toDateString()
    if (day !== lastDay) {
      out.push({ kind: 'day', key: `day:${day}`, label })
      lastDay = day
      prev = null
    }
    if (isSystem(item)) {
      out.push({ kind: 'system', key: item.msgId, text: systemText(item, c) })
      prev = null
      continue
    }
    if (item.state === 'bad') {
      out.push({ kind: 'system', key: item.msgId, text: "A message couldn't be read" })
      prev = null
      continue
    }
    const share = shared.get(item.msgId)
    if (share?.kind === 'folded') continue
    if (share?.kind === 'card') {
      const card = cards.get(share.card)!
      out.push({ kind: 'card', key: item.msgId, card, mine: card.owner === me })
      prev = null
      continue
    }
    if (share?.kind === 'contactAdded') {
      out.push({ kind: 'system', key: item.msgId, text: item.mine ? youAddedLine(nameOf(c)) : addedYouLine(nameOf(c), share.via) })
      prev = null
      continue
    }
    const tight = !!prev && prev.mine === item.mine && item.ts - prev.ts < RUN_MS
    prev = item
    out.push({ kind: 'message', key: item.msgId, message: item, tight, caption: captionFor(item, newest, c) })
  }
  return out
}

function captionFor(m: StoredMessage, newest: StoredMessage | undefined, c: Contact): Caption | null {
  if (m.state === 'sending') return { kind: 'sending' }
  if (m.state === 'waiting') return { kind: 'waiting' }
  if (m.state === 'failed') return { kind: 'failed', text: failureCaption(m, c), retry: m.failure !== 'removed' }
  // "Sent" sits under the newest message only, and only while it is yours: a reply from them clears it.
  if (m.mine && m.state === 'ok' && newest?.msgId === m.msgId) return { kind: 'sent' }
  return null
}

// ---- the People list ----

export interface PersonRow {
  contactId: string
  name: string
  line: string
  /** The row shows a red "Not sent" mark. */
  failed: boolean
  ts: number | null
  unread: number
  removed: boolean
}

export function personRow(c: Contact, items: readonly StoredItem[], readThrough: number): PersonRow {
  const name = nameOf(c)
  const messages = items.filter((i): i is StoredMessage => !isSystem(i))
  const last = messages[messages.length - 1]
  const unread = messages.filter((m) => !m.mine && m.ts > readThrough).length
  const base = { contactId: c.contactId, name, unread, removed: !c.live }
  if (!c.live) {
    const line = c.endedBy === 'me' ? `You removed ${calledOf(c)}` : `${sentenceName(calledOf(c))} removed you`
    return { ...base, line: c.endedBy === 'system' ? 'Chat ended' : line, failed: false, ts: c.endedAt ?? last?.ts ?? null }
  }
  if (!last) return { ...base, line: 'No messages yet', failed: false, ts: null }
  if (last.state === 'failed') return { ...base, line: 'Not sent', failed: true, ts: last.ts }
  const added = addedRowLine(last, c)
  if (added) return { ...base, line: added, failed: false, ts: last.ts }
  const body = last.text ?? "A message couldn't be read"
  return { ...base, line: last.mine ? `You: ${body}` : body, failed: false, ts: last.ts }
}

/**
 * The home row of an add whose stored fallback text can't stand: it named nobody, or it came from someone who has no name
 * here. The line is this app's own, so a name that arrives later is used. Null leaves the text as it is.
 */
function addedRowLine(m: StoredMessage, c: Contact): string | null {
  if (m.share?.event !== 'contactAdded' || !m.sealer || !believed(m.share, m.sealer, null)) return null
  const stale = m.text !== null && namelessAddedText(m.text)
  if (m.mine) return stale ? youAddedLine(nameOf(c)) : null
  return stale || calledOf(c) === 'this person' ? addedYouLine(nameOf(c), m.share.via) : null
}

export const sortRows = (rows: PersonRow[]): PersonRow[] => [...rows].sort((a, b) => (b.ts ?? 0) - (a.ts ?? 0) || a.name.localeCompare(b.name))

/** Either side of a live contact may remove it: a connection is mutual, so the contact role grants nothing. */
export const canRemove = (c: Contact): boolean => c.live
