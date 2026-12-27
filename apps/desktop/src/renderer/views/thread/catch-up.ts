import type { Entry } from '@shared/models'
/** Fewer new messages than this and the room offers no catch-up. */
export const CATCH_UP_MIN = 10
/** The history window the app loads (a page is 100 entries): a count from it alone is a floor, not the whole. */
export const CATCH_UP_WINDOW = 100

/** The slice of `Storage` the read point needs, so tests give a plain map. */
export type PointStore = Pick<Storage, 'getItem' | 'setItem'>

/** The seq of a message still sending (`BotStore.send`): it sorts last and is no place in the room's history. */
const LOCAL_SEQ = Number.MAX_SAFE_INTEGER

/**
 * Where this device last had the room's main chat on screen: a seq, kept per room AND per stay (a member removed and added
 * again has a new stay, so an old point never counts). The owner has one stay (null). No point means no offer: the reader
 * has not seen the room here yet (just joined, re-added, a new device). A stored `LOCAL_SEQ` (older builds saved it after a
 * send, and nothing is past it) is no point either: the next save replaces it.
 */
export const readPointKey = (room: string, stay: number | null) => `kith-catchup-v1-${JSON.stringify([room, stay])}`

export function readPoint(store: PointStore, room: string, stay: number | null): number | null {
  try {
    const raw = store.getItem(readPointKey(room, stay))
    const n = raw === null ? NaN : Number(raw)
    return Number.isInteger(n) && n >= 0 && n !== LOCAL_SEQ ? n : null
  } catch {
    return null
  }
}

/** Only moves forward: a stale or partial list never pulls the point back. */
export function saveReadPoint(store: PointStore, room: string, stay: number | null, seq: number) {
  const known = readPoint(store, room, stay)
  if (known !== null && known >= seq) return
  try {
    store.setItem(readPointKey(room, stay), String(seq))
  } catch {}
}

/** The kinds the host counts for `catchUp`: people's lines and agents' final lines of the main chat (a thread's replies, cards, tool lines and notices are not). */
export const isCatchUpLine = (e: Entry) => !e.threadId && !e.aside && (e.kind === 'user' || (e.kind === 'agent' && e.data.final === true))

/** The newest seq of the main chat the reader can have seen: what the point moves to. 0 when only unsent messages are held. */
export const newestSeq = (entries: Entry[]) => entries.reduce((m, e) => (e.threadId || e.seq === LOCAL_SEQ ? m : Math.max(m, e.seq)), 0)

export interface Offer {
  /** How many loaded messages came after the point. */
  count: number
  /** The history window ends inside the new messages, so there may be more than `count`. */
  partial: boolean
}

/**
 * The offer at the foot of a room: null under CATCH_UP_MIN new messages, and null without a read point. `canLoadOlder`: the
 * loaded history starts after the point, so the count is only what the window holds ("100+" until the host's total is known).
 * `opened`: the newest main-chat seq when the room opened (null until the first page lands).
 */
export function offerFor(entries: Entry[], point: number | null, canLoadOlder: boolean, opened: number | null = Infinity): Offer | null {
  if (point === null || opened === null) return null
  // Only what was there when the room opened: lines that arrive while the reader is here are read live, never offered.
  const count = entries.filter((e) => e.seq > point && e.seq <= opened && isCatchUpLine(e)).length
  const partial = canLoadOlder && !entries.some((e) => !e.threadId && e.seq <= point)
  return count >= CATCH_UP_MIN ? { count, partial } : null
}

const shown = (o: Offer) => (o.partial ? (o.count >= CATCH_UP_WINDOW ? `${CATCH_UP_WINDOW}+` : `${o.count}+`) : String(o.count))

/** "23 new messages", "100+ new messages". */
export const offerText = (o: Offer) => `${shown(o)} new messages`

/** "Catching up on 23 messages…": the host's total once it is known, else what is loaded. */
export const writingText = (o: Offer, total: number | null) => `Catching up on ${total ?? shown(o)} messages…`

export const OVER_LIMIT = 'Over your usage limit.'

export type CatchUpState =
  | { kind: 'offer' }
  | { kind: 'writing' }
  | { kind: 'written'; text: string; count: number }
  | { kind: 'failed'; why: string | null }

/** What a finished call becomes: empty text drops the offer (nothing matched). The rule counts the messages the summary was written from. */
export function resolved(r: { text: string; used: number; total: number }): CatchUpState | null {
  const text = r.text.trim()
  return text ? { kind: 'written', text, count: r.used || r.total } : null
}

/** The host's usage refusal reads as itself, without a retry; every other error is the plain failed line. */
export function failure(e: unknown): CatchUpState {
  const message = e instanceof Error ? e.message : String(e)
  return { kind: 'failed', why: message.includes(OVER_LIMIT) ? OVER_LIMIT : null }
}

/** A second tap while one is writing is ignored (the host also refuses a second at once). */
export const canStart = (s: CatchUpState) => s.kind === 'offer' || s.kind === 'failed'
