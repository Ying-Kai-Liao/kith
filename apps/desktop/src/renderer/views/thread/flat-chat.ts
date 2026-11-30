import { endLine, type Conversation } from '../../../shared/conversation.ts'
import { isChat, type Entry } from '../../../shared/models.ts'
import { isTask } from '../../../shared/tasks.ts'
import { foldTopics } from '../../../shared/topics.ts'
import type { Topic } from '../../../shared/topics.ts'
import { groupExchanges, type BotExchange } from './bot-exchange.ts'
import { classifyPrompt, groupOthers, isRun, isWake, type OthersRun } from './others-run.ts'

export type ChatItem =
  | { id: string; kind: 'separator'; date: number }
  /** `prompt`: a message someone else sent, read as a one-line row inside an others' run. */
  | { id: string; kind: 'entry'; entry: Entry; groupStart: boolean; prompt?: boolean }
  | { id: string; kind: 'exchanges'; entry: Entry; exchanges: BotExchange[] }
  /** A run the owner folded into one card; `entries` are its rows (the root first) and `inner` how they read when it is open. */
  | { id: string; kind: 'topic'; topic: Topic; root: Entry; entries: Entry[]; inner: ChatItem[] }
  /** A task (its first message, `root`) with its thread as one card at the root's place; `inner` is the thread as chat rows. */
  | { id: string; kind: 'task'; root: Entry; thread: Entry[]; inner: ChatItem[] }
  /** What others prompted and the agent answered, as one closed line; `inner` is what it opens to, `needs` what stays under it. */
  | { id: string; kind: 'others'; run: OthersRun; inner: ChatItem[]; needs: ChatItem[] }
  /** A topic changing in the flow: its title between hairlines. */
  | { id: string; kind: 'topicDivider'; topic: Topic }
  /** Where a room run ended: "Used all 10 turns", "Worked it out · 6 of 10 turns", "You stopped it · 4 of 10 turns used". */
  | { id: string; kind: 'ending'; conversation: Conversation; text: string; more: boolean }

/** Your own message keeps its `user-<nonce>` id when the host confirms it, so the row doesn't redraw. */
export const stableId = (e: Entry) => (e.kind === 'user' && e.data.clientNonce ? `user-${e.data.clientNonce}` : e.id)

/**
 * The chat is flat: the chat's entries and every thread's replies in one list, oldest first by `createdAt`. An entry
 * that is in both the chat and a thread fetch counts once (the newer revision wins).
 */
export function flatEntries(entries: Entry[]): Entry[] {
  const byId = new Map<string, Entry>()
  for (const e of entries) {
    const known = byId.get(stableId(e))
    if (!known || e.rev >= known.rev) byId.set(stableId(e), e)
  }
  // Array.prototype.sort is stable: entries of one instant keep the order they arrived in.
  return [...byId.values()].sort((a, b) => a.createdAt - b.createdAt)
}

/**
 * Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's messages arrive
 * whole (Grok Bot's `send_message`); what it writes along the way, its tool calls included, never shows. Runs of bot exchanges with one peer become one item.
 */
export function buildChat(entries: Entry[], endings: Conversation[] = [], fold = true, group = false): ChatItem[] {
  const out: ChatItem[] = []
  let lastDate: number | null = null
  let lastAuthor: string | null = null
  // A wake-up never shows.
  let flat = flatEntries(entries).filter((e) => !isWake(e))
  // A task's thread leaves the list for its card. Only at the top: inside a card or a topic the rows are plain.
  const tasks = new Map<string, Entry[]>()
  if (fold) {
    for (const e of flat) if (isTask(e)) tasks.set(e.id, [])
    if (tasks.size) {
      flat = flat.filter((e) => {
        const thread = e.threadId ? tasks.get(e.threadId) : undefined
        thread?.push(e)
        return !thread
      })
    }
  }
  // A topic's rows leave the room's list for its card (and read as a flat chat again inside it, with no topics of its own).
  const { folds, hidden } = fold ? foldTopics(flat) : { folds: new Map<string, Entry[]>(), hidden: new Set<Entry>() }
  const slots = groupExchanges(hidden.size ? flat.filter((x) => !hidden.has(x)) : flat)
  // In a 1:1 chat what others prompted folds into one line; a group keeps its rows, and a task's or topic's root its place.
  const arranged = fold && !group ? groupOthers(slots, (e) => folds.has(e.id) || tasks.has(e.id)) : slots
  for (const slot of arranged) {
    if (isRun(slot)) {
      const first = slot.first.createdAt
      if (lastDate === null || first - lastDate > 3_600_000) out.push({ id: `sep-${slot.first.id}`, kind: 'separator', date: first })
      out.push(othersItem(slot))
      lastAuthor = null
      lastDate = Math.max(first, ...runTimes(slot))
      continue
    }
    const { entry: e, exchanges } = slot
    const members = folds.get(e.id)
    if (members) {
      const newest = members.reduce((m, x) => Math.max(m, x.createdAt), e.createdAt)
      if (lastDate === null || e.createdAt - lastDate > 3_600_000) out.push({ id: `sep-${e.id}`, kind: 'separator', date: e.createdAt })
      out.push({ id: `topicline-${stableId(e)}`, kind: 'topicDivider', topic: e.data.topic! })
      out.push({ id: `topic-${stableId(e)}`, kind: 'topic', topic: e.data.topic!, root: e, entries: members, inner: buildChat(members, [], false).filter((i) => i.kind !== 'separator') })
      lastAuthor = null
      lastDate = newest
      continue
    }
    const thread = tasks.get(e.id)
    if (thread) {
      if (lastDate === null || e.createdAt - lastDate > 3_600_000) out.push({ id: `sep-${e.id}`, kind: 'separator', date: e.createdAt })
      out.push({ id: `task-${stableId(e)}`, kind: 'task', root: e, thread, inner: buildChat(thread, [], false).filter((i) => i.kind !== 'separator') })
      lastAuthor = null
      lastDate = thread.reduce((m, x) => Math.max(m, x.createdAt), e.createdAt)
      continue
    }
    const id = stableId(e)
    const at = e.createdAt
    if (lastDate === null || at - lastDate > 3_600_000) {
      out.push({ id: `sep-${id}`, kind: 'separator', date: at })
      lastAuthor = null
    }
    if (exchanges) {
      out.push({ id, kind: 'exchanges', entry: e, exchanges })
      lastAuthor = null
      lastDate = at
      continue
    }
    // In a group each bot is its own author.
    const prompted = e.kind === 'user' ? classifyPrompt(e) : null
    const author = e.kind === 'user' ? (e.data.sender?.botId ? `bot:${e.data.sender.botId}` : prompted?.by === 'other' ? `prompter:${prompted.who.kind}:${prompted.who.name ?? ''}` : 'user') : e.kind === 'agent' ? `agent:${e.data.author ?? ''}` : e.kind
    out.push({ id, kind: 'entry', entry: e, groupStart: author !== lastAuthor })
    lastAuthor = author === 'user' || e.kind === 'agent' || e.kind === 'user' ? author : null
    lastDate = at
  }
  return endings.length ? withEndings(out, entries, endings) : out
}

/**
 * Each ended run's line goes after the last reply that belonged to it (a late one came after the end, so it doesn't
 * count), or after the message that opened it when nobody answered. A run whose messages aren't loaded has no place.
 */
function withEndings(items: ChatItem[], entries: Entry[], endings: Conversation[]): ChatItem[] {
  const flat = flatEntries(entries)
  const after = new Map<string, ChatItem[]>()
  for (const c of endings) {
    const line = endLine(c)
    if (!line) continue
    const replies = flat.filter((e) => e.data.conversation === c.id && e.data.late !== true && isChat(e))
    const anchor = replies.at(-1) ?? flat.find((e) => e.id === c.opening)
    if (!anchor) continue
    const key = stableId(anchor)
    after.set(key, [...(after.get(key) ?? []), { id: `end-${c.id}`, kind: 'ending', conversation: c, ...line }])
  }
  if (!after.size) return items
  return items.flatMap((item) => (item.kind === 'entry' && after.has(item.id) ? [item, ...after.get(item.id)!] : [item]))
}

const runTimes = (run: OthersRun) => [...run.parts.flatMap((p) => (p.kind === 'exchange' ? p.exchanges.map((x) => x.createdAt) : [p.entry.createdAt])), ...run.needs.map((e) => e.createdAt)]

/** The run as one item: its parts read as rows (prompts one line each, replies grouped by author), its needs apart. */
function othersItem(run: OthersRun): ChatItem {
  const inner: ChatItem[] = []
  let author: string | null = null
  for (const p of run.parts) {
    if (p.kind === 'exchange') {
      inner.push({ id: stableId(p.entry), kind: 'exchanges', entry: p.entry, exchanges: p.exchanges })
      author = null
    } else if (p.kind === 'prompt') {
      inner.push({ id: stableId(p.entry), kind: 'entry', entry: p.entry, groupStart: true, prompt: true })
      author = null
    } else {
      const by = p.entry.data.author ?? p.entry.botId
      inner.push({ id: stableId(p.entry), kind: 'entry', entry: p.entry, groupStart: by !== author })
      author = by
    }
  }
  const needs: ChatItem[] = run.needs.map((e) => ({ id: stableId(e), kind: 'entry', entry: e, groupStart: true }))
  return { id: `others-${stableId(run.first)}`, kind: 'others', run, inner, needs }
}
