// What is waiting on the owner, derived from the stores the app already has: a question or permission in a chat, a
// guest's request, a bot from outside asking in. A port of the asks half of apps/ios/Kit/Sources/KithUI/Store/BoardModel.swift;
// nothing here is fetched or kept, so a changed store changes the asks. The Feed and the sidebar only lay these out.
import { connectOf } from './connect-card.ts'
import { cardHeading, cardQuestion, type BotGuest } from './bot-guests.ts'
import { limitOf, limitQuestion } from './usage-limits.ts'
import { promptWho, type GuestPrompt } from './mac-role.ts'
import { type Bot, type Entry } from './models.ts'
import { isTask, taskTitle } from './tasks.ts'

/** A room on a computer: what a row opens. */
export interface AskTarget {
  computerId: string
  botId: string
}

/** What a computer that can't be reached right now is, for the chip on its items. */
export type AskTrouble = 'unreachable' | 'catchingUp'

/** What one computer gives the asks, as plain values copied from its store. */
export interface AsksComputer {
  id: string
  hostName: string
  trouble?: AskTrouble | null
  /** The rooms this account sees there: on a joined computer only the agents granted to it. */
  bots: Bot[]
  entries: ReadonlyMap<string, Entry[]>
  /** Guests' requests for this account's answer (owned computers only). */
  guestPrompts?: GuestPrompt[]
  /** Bots from outside waiting for this account's allow (owned computers only). */
  botRequests?: BotGuest[]
}

/** A question or permission waiting on you. */
export interface Ask {
  id: string
  target: AskTarget
  hostName: string
  /** Who is asking: the bot, or `person · agent` for a guest. */
  botName: string
  /** The task thread it sits in, when it sits in one. */
  thread: string | null
  threadTitle: string | null
  question: string
  detail: string
  at: number
  trouble: AskTrouble | null
  /** A guest's request: outside any chat of this account's own, so it has no room to open. */
  guest: boolean
  /** An agent's at-limit card (an owner's run waits under it): answered in place in the Feed, not as a row. */
  limit?: Entry
}

export interface AsksModel {
  needsYou: Ask[]
}

const pendingPermission = (e: Entry) => e.kind === 'permission' && e.data.status === 'pending'

/** A card this account may answer, as the host says (`canAnswer`); from an older host, a guest's card in a chat of this account's own is the owner's to answer, not this one's. */
const isMine = (e: Entry) => pendingPermission(e) && (e.data.canAnswer ?? e.data.approver !== 'owner')

/** Questions waiting on you in one chat: the count on a Crew row. */
export const pendingQuestions = (entries: readonly Entry[]) => entries.filter(isMine).length

/** What a permission card wants, as the line a row shows. */
export function decisionQuestion(entry: Entry): string {
  const limit = limitQuestion(entry)
  if (limit) return limit
  if (entry.data.card && entry.data.secret) return `Needs a key for ${entry.data.secret.service}`
  const connect = connectOf(entry)
  if (connect) return `Wants you to connect ${connect.title}`
  switch (entry.data.toolKind) {
    case 'execute':
      return 'Wants to run a command'
    case 'edit':
    case 'delete':
    case 'move':
      return 'Wants to change files'
    case 'fetch':
      return 'Wants to access the web'
    case 'read':
    case 'search':
      return 'Wants to read files'
    default:
      return 'Wants to use a tool'
  }
}

export function buildAsks(computers: AsksComputer[]): AsksModel {
  const decisions: Ask[] = []
  for (const computer of computers) {
    const trouble = computer.trouble ?? null
    for (const bot of computer.botRequests ?? []) {
      decisions.push({
        id: `${computer.id}/bot/${bot.botId}`,
        target: { computerId: computer.id, botId: bot.botId },
        hostName: computer.hostName,
        botName: cardHeading(bot),
        thread: null,
        threadTitle: null,
        question: cardQuestion(bot),
        detail: cardQuestion(bot),
        at: bot.createdAt,
        trouble,
        guest: true,
      })
    }
    for (const prompt of computer.guestPrompts ?? []) {
      decisions.push({
        id: `${computer.id}/${prompt.entryId}`,
        target: { computerId: computer.id, botId: prompt.botId },
        hostName: computer.hostName,
        botName: promptWho(prompt),
        thread: null,
        threadTitle: null,
        question: prompt.title,
        detail: prompt.title,
        at: prompt.createdAt,
        trouble,
        guest: true,
      })
    }
    for (const bot of computer.bots) {
      const target = { computerId: computer.id, botId: bot.id }
      const entries = computer.entries.get(bot.id) ?? []
      const titles = new Map(entries.filter(isTask).map((t) => [t.id, taskTitle(t)]))
      for (const entry of entries) {
        if (!isMine(entry)) continue
        decisions.push({
          id: `${computer.id}/${entry.id}`,
          target,
          hostName: computer.hostName,
          botName: bot.name,
          thread: entry.threadId ?? null,
          threadTitle: (entry.threadId && titles.get(entry.threadId)) || null,
          question: decisionQuestion(entry),
          detail: entry.data.title ?? '',
          at: entry.createdAt,
          trouble,
          guest: false,
          ...(limitOf(entry) ? { limit: entry } : {}),
        })
      }
    }
  }
  return { needsYou: decisions.sort((a, b) => (a.at !== b.at ? a.at - b.at : a.id < b.id ? -1 : 1)) }
}

/** The count on the Feed row: questions waiting on you, on every computer. */
export const asksWaiting = (asks: AsksModel) => asks.needsYou.length
