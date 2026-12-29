import { isChat, type Attachment, type Entry } from '../../../shared/models.ts'
import type { SendFrom } from '../../../shared/host-contract.gen.ts'
import { plainFirstLine } from '../../../shared/topics.ts'
import { botExchange } from './bot-exchange.ts'
import { classifyPrompt, isWake, type Prompter } from './others-run.ts'
import { OWNER_VIEW, personPost, type Viewer } from './person-post.ts'

/** The event a topic divider raises to open that topic's room. */
export const OPEN_ROOM = 'kith:open-room'

/**
 * Which topic's room is open over a chat (null: the chat shows). Every way out lands on the chat, never further: Back,
 * Escape and picking the same chat again in the sidebar all clear it; picking another chat remounts the thread, which
 * starts from null. Opening replaces, so a second open never stacks two rooms.
 */
export type RoomNav = string | null
export type RoomNavEvent = { kind: 'open'; topic: string } | { kind: 'back' } | { kind: 'escape'; blocked: boolean } | { kind: 'reselect' }

export function roomNav(state: RoomNav, event: RoomNavEvent): RoomNav {
  switch (event.kind) {
    case 'open': return event.topic
    case 'back':
    case 'reselect': return null
    // A sheet, menu or dropdown owns its Escape: it closed itself (or marked the key handled); the room stays.
    case 'escape': return event.blocked ? state : null
  }
}

/** Escape and ⌘[ are Back. */
export const isBackKey = (e: { key: string; metaKey: boolean }): boolean => e.key === 'Escape' || (e.metaKey && e.key === '[')

/** Escape leaves a room only when nothing else took the key: not handled by a layer, not a held key, no dialog or menu open. */
export function escapeBlocked(e: { defaultPrevented: boolean; repeat: boolean; isComposing: boolean }, overlayOpen: boolean): boolean {
  return e.defaultPrevented || e.repeat || e.isComposing || overlayOpen
}

/** A reply longer than this many lines reads as a summary and "more · N lines". */
export const LONG_LINES = 4
/** How many messages a room shows before "Earlier · N more". */
export const ROOM_PAGE = 40

export interface RoomMessage {
  id: string
  text: string
  /** The first line of a long reply; null when it reads whole. */
  gist: string | null
  lines: number
}

type Who = Prompter | { kind: 'bot'; name: string }

/** What a person's line came with; `botId` is where the files are read from. */
interface Sent {
  attachments?: Attachment[]
  botId?: string
}

export type RoomRow =
  | { kind: 'earlier'; id: string; more: number }
  | { kind: 'day'; id: string; at: number }
  /** What someone else asked, as a PromptLine (v52 `mline`): who, then the text on one line. */
  | ({ kind: 'prompt'; id: string; who: Who; text: string; at: number } & Sent)
  /** One of Kai's own lines. */
  | ({ kind: 'kai'; id: string; text: string; at: number } & Sent)
  /** Another person's message, whole. `head`: the first of their run, with face and name. */
  | { kind: 'person'; id: string; entry: Entry; person: string | null; head: boolean; at: number }
  /** Consecutive replies of one agent to one party: one face and name, the time once. */
  | { kind: 'group'; id: string; author: string; to: string | null; at: number; messages: RoomMessage[] }

/**
 * What the room shows of an entry: a said line, an agent's final reply, or an agent-to-agent message. Working steps (an
 * agent's text that isn't final), unanswered runs, wake-ups, tool calls, other notices and the like stay out, as on iPhone.
 */
interface Said {
  id: string
  at: number
  body:
    | ({ kind: 'kai'; text: string } & Sent)
    | ({ kind: 'prompt'; who: Who; text: string } & Sent)
    | { kind: 'person'; entry: Entry; person: string | null }
    | { kind: 'reply'; author: string; to: string | null; text: string }
}

const textOf = (e: Entry) => (e.data.text ?? '').trim()

const sameDay = (a: number, b: number) => {
  const x = new Date(a)
  const y = new Date(b)
  return x.getFullYear() === y.getFullYear() && x.getMonth() === y.getMonth() && x.getDate() === y.getDate()
}

/** An entry in the room's own order: time, then the host's sequence. */
const byTime = (a: Entry, b: Entry) => a.createdAt - b.createdAt || a.seq - b.seq

export function message(id: string, body: string): RoomMessage {
  const lines = body.split('\n').filter((l) => l.trim()).length
  return { id, text: body, gist: lines > LONG_LINES ? plainFirstLine(body) || body.split('\n')[0]! : null, lines }
}

/** Who each said line is from, with agent-to-agent traffic read as messages with a `→ @to`. */
function said(entries: Entry[], viewer: Viewer): Said[] {
  const out: Said[] = []
  // Whoever prompted a thread last: the agent that answers it is answering them.
  const askedBy = new Map<string, string | null>()
  for (const e of entries) {
    if (isWake(e) || (e.kind === 'agent' && (!isChat(e) || e.data.unanswered))) continue
    const thread = e.threadId ?? e.id
    const x = botExchange(e)
    if (x) {
      out.push({ id: `${e.id}-ask`, at: e.createdAt, body: { kind: 'reply', author: x.message.sourceBotId, to: x.message.targetBotId, text: x.message.text } })
      if (x.message.reply) out.push({ id: `${e.id}-reply`, at: e.createdAt, body: { kind: 'reply', author: x.message.targetBotId, to: x.message.sourceBotId, text: x.message.reply } })
      continue
    }
    const text = textOf(e)
    // A person can send files with no words.
    const sent: Sent = e.kind === 'user' && e.data.attachments?.length ? { attachments: e.data.attachments, botId: e.botId } : {}
    if (!text && !sent.attachments) continue
    const post = personPost(e, viewer)
    if (post) {
      askedBy.set(thread, null)
      out.push({ id: e.id, at: e.createdAt, body: { kind: 'person', entry: e, person: post.person } })
    } else if (e.kind === 'user') {
      const sender = e.data.sender?.botId
      const c = classifyPrompt(e)
      if (sender) {
        askedBy.set(thread, sender)
        out.push({ id: e.id, at: e.createdAt, body: { kind: 'prompt', who: { kind: 'bot', name: sender }, text, ...sent } })
      } else if (c.by === 'other') {
        askedBy.set(thread, c.who.kind === 'agent' ? (c.who.name ?? null) : null)
        out.push({ id: e.id, at: e.createdAt, body: { kind: 'prompt', who: c.who, text, ...sent } })
      } else {
        askedBy.set(thread, null)
        out.push({ id: e.id, at: e.createdAt, body: { kind: 'kai', text, ...sent } })
      }
    } else if (e.kind === 'agent') {
      out.push({ id: e.id, at: e.createdAt, body: { kind: 'reply', author: e.data.author ?? e.botId, to: askedBy.get(thread) ?? null, text } })
    }
  }
  return out
}

/**
 * A topic's room as rows, oldest first, opening at the newest: the newest `limit` messages with "Earlier · N more" for
 * the rest, day dividers, prompts as one-line PromptLines, and an agent's consecutive replies under one face and name.
 */
export function buildRoom(entries: Entry[], limit = ROOM_PAGE, viewer: Viewer = OWNER_VIEW): RoomRow[] {
  const all = said([...entries].sort(byTime), viewer)
  const shown = all.slice(Math.max(0, all.length - limit))
  const rows: RoomRow[] = []
  if (shown.length < all.length) rows.push({ kind: 'earlier', id: 'earlier', more: all.length - shown.length })
  let day: number | null = null
  let group: Extract<RoomRow, { kind: 'group' }> | null = null
  for (const s of shown) {
    if (day === null || !sameDay(day, s.at)) {
      rows.push({ kind: 'day', id: `day-${s.id}`, at: s.at })
      group = null
    }
    day = s.at
    const b = s.body
    if (b.kind === 'reply') {
      if (group && group.author === b.author && group.to === b.to) group.messages.push(message(s.id, b.text))
      else rows.push((group = { kind: 'group', id: `group-${s.id}`, author: b.author, to: b.to, at: s.at, messages: [message(s.id, b.text)] }))
      continue
    }
    group = null
    if (b.kind === 'person') {
      const last = rows.at(-1)
      rows.push({ kind: 'person', id: s.id, entry: b.entry, person: b.person, head: !(last?.kind === 'person' && last.person === b.person), at: s.at })
      continue
    }
    rows.push({ ...b, id: s.id, at: s.at })
  }
  return rows
}

/** Agents of the room, the last to speak first: who the message box tags by default, and who `@` lists as "in this topic". */
export function roomAgents(entries: Entry[]): string[] {
  const out: string[] = []
  const newest = [...entries].sort(byTime).reverse()
  for (const e of newest) {
    if (e.kind !== 'agent' && !botExchange(e)) continue
    const id = e.kind === 'agent' ? (e.data.author ?? e.botId) : e.botId
    if (!out.includes(id)) out.push(id)
  }
  // A room of read-only one-shot asks has only the asked agents' chats to name.
  if (!out.length) for (const e of newest) if (!out.includes(e.botId)) out.push(e.botId)
  return out
}

/**
 * Where a send from the room starts: a thread of `botId`'s the room shows (the host derives the topic from it), else any
 * thread the room shows. A line with no thread of its own is its own root. Null when the room has no line to send from.
 */
export function sendFrom(entries: Entry[], botId: string): SendFrom | null {
  const newest = [...entries].sort(byTime).reverse()
  const pick = newest.find((e) => e.botId === botId) ?? newest[0]
  return pick ? { botId: pick.botId, rootId: pick.threadId ?? pick.id } : null
}
