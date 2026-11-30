import type { Entry } from '../../../shared/models.ts'
import { plainFirstLine } from '../../../shared/topics.ts'
import { peerOf, type BotExchange, type ChatSlot } from './bot-exchange.ts'

/** Who prompted a user message, for the fold: Kai himself (the app, a terminal at his Mac), someone else, or unknown (old data). */
export function promptedBy(e: Entry): 'mine' | 'other' | 'unknown' {
  const kind = e.data.prompter?.kind
  if (!kind) return 'unknown'
  return kind === 'app' || kind === 'terminal' ? 'mine' : 'other'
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

/** One thing in a run of others' work, oldest first: a prompt, an agent's reply, or bot-to-bot exchanges. */
export type RunPart = { kind: 'prompt'; entry: Entry } | { kind: 'reply'; entry: Entry } | { kind: 'exchange'; entry: Entry; exchanges: BotExchange[] }

/** A run of what others prompted (and the agent's replies to it) between two things of Kai's. */
export interface OthersRun {
  first: Entry
  parts: RunPart[]
  /** What needs Kai and stays out of the fold: a pending ask, an error notice, a reply that failed. */
  needs: Entry[]
}

export type Slot = ChatSlot | OthersRun
export const isRun = (s: Slot): s is OthersRun => 'parts' in s

const isGuestSender = (e: Entry) => !!e.data.sender?.botId

/** An entry that is Kai's to see right away, even when someone else's prompt caused it. */
function needsKai(e: Entry): boolean {
  if (e.kind === 'permission') return e.data.status === 'pending'
  if (e.kind === 'notice') return e.data.style === 'error'
  return e.kind === 'agent' && e.data.unanswered === true
}

/**
 * Walks the chat's slots and gathers each run of others' work into one slot: user messages another party prompted
 * (manager, schedule, agent, person), the agent's replies to them (same turn) and bot-to-bot exchanges. Anything of
 * Kai's, or without a known prompter, ends the run. Asks and failures that need Kai ride along as `needs`. `keep`
 * says which entries must stay as they are (a task's first message, a topic's root).
 */
export function groupOthers(slots: ChatSlot[], keep: (e: Entry) => boolean): Slot[] {
  const out: Slot[] = []
  // Who prompted the newest user message of each turn so far; an agent entry is answering them.
  const asked = new Map<number, 'mine' | 'other' | 'unknown'>()
  let run: OthersRun | null = null
  const add = (first: Entry, part: RunPart) => {
    if (!run) {
      run = { first, parts: [], needs: [] }
      out.push(run)
    }
    run.parts.push(part)
  }
  for (const slot of slots) {
    const e = slot.entry
    const prompt = e.kind === 'user' && !slot.exchanges && !isGuestSender(e)
    if (prompt) asked.set(e.turn, promptedBy(e))
    if (keep(e)) {
      out.push(slot)
      run = null
      continue
    }
    const answering = e.turn > 0 && asked.get(e.turn) === 'other'
    if (slot.exchanges) {
      add(e, { kind: 'exchange', entry: e, exchanges: slot.exchanges })
    } else if (prompt && promptedBy(e) === 'other') {
      add(e, { kind: 'prompt', entry: e })
    } else if (answering && (e.kind === 'agent' || e.kind === 'permission' || e.kind === 'notice') && needsKai(e)) {
      if (run) (run as OthersRun).needs.push(e)
      else out.push(slot)
    } else if (answering && e.kind === 'agent') {
      add(e, { kind: 'reply', entry: e })
    } else {
      out.push(slot)
      run = null
    }
  }
  return out
}

/** A party named in the line: a kind from `prompter` or a bot (an exchange's peer), with its id. */
export interface Who {
  kind: 'manager' | 'schedule' | 'agent' | 'person' | 'bot'
  name?: string
}

export interface OthersSummary {
  who: Who[]
  replies: number
  topics: string[]
  /** The bot whose face leads the line: the last to reply, else the chat's own. */
  face: string
}

/** The longest a topic reads in the line before it is cut. */
const TOPIC_MAX = 36

function topicOf(e: Entry, text: string | undefined): string {
  const title = e.data.topic?.title ?? plainFirstLine(text)
  return title.length > TOPIC_MAX ? `${title.slice(0, TOPIC_MAX - 1).trimEnd()}…` : title
}

export function summarize(run: OthersRun): OthersSummary {
  const who = new Map<string, Who>()
  const topics: string[] = []
  let replies = 0
  let face = run.first.botId
  const topic = (t: string) => {
    if (t && !topics.includes(t)) topics.push(t)
  }
  for (const p of run.parts) {
    if (p.kind === 'reply') {
      replies++
      face = p.entry.data.author ?? p.entry.botId
    } else if (p.kind === 'prompt') {
      const k = p.entry.data.prompter!
      const kind = (['manager', 'schedule', 'agent'].includes(k.kind) ? k.kind : 'person') as Who['kind']
      who.set(`${kind}:${k.name ?? ''}`, { kind, name: k.name })
      topic(topicOf(p.entry, p.entry.data.text))
    } else {
      for (const x of p.exchanges) {
        const peer = peerOf(x)
        who.set(`bot:${peer}`, { kind: 'bot', name: peer })
        topic(topicOf(p.entry, x.message.text))
        if (x.message.reply) replies++
        face = peer
      }
    }
  }
  return { who: [...who.values()], replies, topics, face }
}

/** "A, B +1": at most two names, then how many more. */
export function listOf(names: string[], max = 2): string {
  const shown = names.slice(0, max).join(', ')
  return names.length > max ? `${shown} +${names.length - max}` : shown
}

/** The closed line's words: a bold lead ("Worked with Egan, Owen +1") and the rest ("3 replies · Fix login, Docs"). */
export function lineCopy(s: OthersSummary, name: (w: Who) => string): { lead: string; rest: string } {
  const names = [...new Set(s.who.map(name))]
  const replies = s.replies === 0 ? 'no replies yet' : s.replies === 1 ? '1 reply' : `${s.replies} replies`
  return { lead: names.length ? `Worked with ${listOf(names)}` : 'Worked on its own', rest: [replies, listOf(s.topics)].filter(Boolean).join(' · ') }
}

/** The ids of every row a run holds, needs included (searching and focusing look for a row here). */
export function runIds(run: OthersRun): string[] {
  return [...run.parts.flatMap((p) => (p.kind === 'exchange' ? p.exchanges.map((x) => x.id) : [p.entry.id])), ...run.needs.map((e) => e.id)]
}
