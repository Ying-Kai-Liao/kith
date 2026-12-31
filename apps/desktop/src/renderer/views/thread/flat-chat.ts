import { endLine, type Conversation } from '../../../shared/conversation.ts'
import { isChat, type Entry } from '../../../shared/models.ts'
import { richCardOf } from '../../../shared/rich-card.ts'
import { isUnsent } from '../../../shared/room-unsend.ts'
import { foldTopics } from '../../../shared/topics.ts'
import type { Topic } from '../../../shared/topics.ts'
import { groupExchanges, type BotExchange } from './bot-exchange.ts'
import { classifyPrompt, isWake } from './others-run.ts'
import { OWNER_VIEW, personPost, type Viewer } from './person-post.ts'

export type ChatItem =
  | { id: string; kind: 'separator'; date: number }
  /** `prompt`: a message someone else sent, read as a one-line row inside an others' run. */
  | { id: string; kind: 'entry'; entry: Entry; groupStart: boolean; prompt?: boolean }
  | { id: string; kind: 'exchanges'; entry: Entry; exchanges: BotExchange[] }
  /** A run the owner folded into one card; `entries` are its rows (the root first) and `inner` how they read when it is open. */
  | { id: string; kind: 'topic'; topic: Topic; root: Entry; entries: Entry[]; inner: ChatItem[] }
  /** A topic changing in the flow: its title between hairlines. A click opens its room. */
  | { id: string; kind: 'topicDivider'; topic: { id: string; title: string }; room: boolean }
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

/** Whether anyone but the owner has sat in this chat: a person's line, or their join. */
export const hasPeopleIn = (entries: readonly Entry[]) => entries.some((e) => !!e.data.sender?.person || e.data.notice === 'personJoined')

/**
 * An entry drawn as a card that stands in the flow of an agent's messages: its agent's id, null when it names none, and
 * undefined for anything else. A reply drawn as a card is an agent's entry already.
 */
export function cardAuthor(e: Entry): string | null | undefined {
  const card = e.kind === 'notice' ? richCardOf(e.data)?.type : undefined
  const is = e.kind === 'permission' || (e.kind === 'notice' && (!!e.data.connectionRequest || !!e.data.handoff || card === 'plan' || card === 'schedule'))
  return is ? (e.data.author ?? null) : undefined
}

/** A group with people starts a new run after this long without the same author writing. */
const RUN_GAP = 5 * 60_000

/**
 * Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's messages arrive
 * whole (Grok Bot's `send_message`); what it writes along the way, its tool calls included, never shows. Runs of bot exchanges with one peer become one item.
 */
export function buildChat(entries: Entry[], endings: Conversation[] = [], fold = true, group = false, titleOf: (topicId: string) => string | undefined = () => undefined, viewer: Viewer = OWNER_VIEW): ChatItem[] {
  const out: ChatItem[] = []
  let lastDate: number | null = null
  let lastAuthor: string | null = null
  let lastTopic: string | null = null
  const peopled = group && (viewer.member || hasPeopleIn(entries))
  // A wake-up never shows, nor does an aside line (a routine's run, an agent-to-agent ask): those are for the topic's room.
  // Live events carry aside lines too, so the filter is here and not only in the host's history.
  let flat = flatEntries(entries).filter((e) => !isWake(e) && !e.aside)
  // In a 1:1 chat Kai sees his own lines and the agent's replies. What others prompted is for the room of its topic; a
  // group keeps every row, and a topic's or task's inside rows are the ones the owner folded.
  if (fold && !group) flat = flat.filter((e) => !(e.kind === 'user' && !e.data.sender?.botId && classifyPrompt(e).by === 'other'))
  // A topic's rows leave the room's list for its card (and read as a flat chat again inside it, with no topics of its own).
  const { folds, hidden } = fold ? foldTopics(flat) : { folds: new Map<string, Entry[]>(), hidden: new Set<Entry>() }
  const slots = groupExchanges(hidden.size ? flat.filter((x) => !hidden.has(x)) : flat)
  for (const slot of slots) {
    const { entry: e, exchanges } = slot
    const members = folds.get(e.id)
    if (members) {
      const newest = members.reduce((m, x) => Math.max(m, x.createdAt), e.createdAt)
      if (lastDate === null || e.createdAt - lastDate > 3_600_000) out.push({ id: `sep-${e.id}`, kind: 'separator', date: e.createdAt })
      out.push({ id: `topicline-${stableId(e)}`, kind: 'topicDivider', topic: e.data.topic!, room: false })
      out.push({ id: `topic-${stableId(e)}`, kind: 'topic', topic: e.data.topic!, root: e, entries: members, inner: buildChat(members, [], false, false, undefined, viewer).filter((i) => i.kind !== 'separator') })
      lastAuthor = null
      lastDate = newest
      continue
    }
    const id = stableId(e)
    const at = e.createdAt
    if (lastDate === null || at - lastDate > 3_600_000) {
      out.push({ id: `sep-${id}`, kind: 'separator', date: at })
      lastAuthor = null
    }
    // A task's lines sit in the flow like any other; where the topic changes (overlapping tasks, a routine's telling
    // line) its title stands between hairlines. A line with no topic, or one older than the topics, gets no divider.
    if (fold && !group && e.topicId && e.topicId !== lastTopic) {
      out.push({ id: `topic-${e.topicId}-${id}`, kind: 'topicDivider', topic: { id: e.topicId, title: titleOf(e.topicId) ?? 'Chat' }, room: true })
      lastAuthor = null
    }
    if (fold && !group && e.topicId) lastTopic = e.topicId
    if (exchanges) {
      out.push({ id, kind: 'exchanges', entry: e, exchanges })
      lastAuthor = null
      lastDate = at
      continue
    }
    // In a group each bot is its own author.
    const prompted = e.kind === 'user' ? classifyPrompt(e) : null
    const post = personPost(e, viewer)
    // With people, a card belongs to its agent's run: no second face or name right after that agent's message.
    const carded = peopled ? cardAuthor(e) : undefined
    const author = carded ? `agent:${carded}` : e.kind === 'user' ? (post ? `person:${post.person ?? ''}` : e.data.sender?.botId ? `bot:${e.data.sender.botId}` : prompted?.by === 'other' ? `prompter:${prompted.who.kind}:${prompted.who.name ?? ''}` : 'user') : e.kind === 'agent' ? `agent:${e.data.author ?? ''}` : e.kind
    out.push({ id, kind: 'entry', entry: e, groupStart: author !== lastAuthor || (peopled && lastDate !== null && at - lastDate > RUN_GAP) })
    // A message taken back shows no name, so the next one starts its run again.
    lastAuthor = (carded || e.kind === 'agent' || e.kind === 'user') && !(peopled && isUnsent(e)) ? author : null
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
