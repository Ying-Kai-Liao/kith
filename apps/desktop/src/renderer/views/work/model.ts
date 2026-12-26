// What the Work view draws: pure, so a node test covers the merge across computers without a screen.
import type { Topic, WorkPart } from '../project/model.ts'
import { topicCount } from '../project/model.ts'
import type { Peek } from '../../../shared/handoff-peek.ts'

/** One owned computer's answer: its id and the sections its `workItems` last gave. */
export interface WorkSource {
  computerId: string
  sections: WorkPart[]
}

/** A topic and the computer that holds it. */
export interface WorkRowItem {
  topic: Topic
  computerId: string
}

/** A project's header and rows, merged over every computer that has topics in it. `project` is null for "Not in a project". */
export interface WorkGroup {
  project: { id: string; name: string } | null
  kind: string | null
  glance: NonNullable<WorkPart['glance']>
  /** The computer whose answer the glance blocks came from. */
  glanceFrom: string | null
  rows: WorkRowItem[]
  /** Open handoffs whose receiving agent works in this project. */
  handoffs: HandoffItem[]
}

/** An open handoff and the computer that holds it. */
export interface HandoffItem {
  peek: Peek
  computerId: string
}

/** A handoff read with the project of its receiving agent (null when it has none). */
export interface HandoffInProject extends HandoffItem {
  project: { id: string; name: string } | null
}

export const yourTurn = (t: Topic) => !!t.ask

/** Topics with an ask first, then the newest; the sort is stable, so a tie keeps the order the host sent. */
const order = (a: WorkRowItem, b: WorkRowItem) => Number(yourTurn(b.topic)) - Number(yourTurn(a.topic)) || b.topic.updatedAt - a.topic.updatedAt

/**
 * Every computer's sections merged by project: one group per project id, in the order the projects first appear
 * (computers in the order given, sections as the host sent them), "Not in a project" last. A group with no topics is left out.
 */
export function mergeWork(sources: WorkSource[]): WorkGroup[] {
  const groups = new Map<string, WorkGroup>()
  for (const src of sources) {
    for (const s of src.sections) {
      if (!s.topics.length) continue
      const key = s.project?.id ?? ''
      let g = groups.get(key)
      if (!g) groups.set(key, (g = { project: s.project ?? null, kind: null, glance: [], glanceFrom: null, rows: [], handoffs: [] }))
      g.kind ??= s.kind?.title ?? null
      // The first computer that sends glance blocks wins, so the blocks come from one answer and never mix.
      if (!g.glance.length && s.glance?.length) {
        g.glance = s.glance
        g.glanceFrom = src.computerId
      }
      for (const topic of s.topics) g.rows.push({ topic, computerId: src.computerId })
    }
  }
  for (const g of groups.values()) g.rows.sort(order)
  const all = [...groups.entries()]
  return [...all.filter(([k]) => k), ...all.filter(([k]) => !k)].map(([, g]) => g)
}

/**
 * Open handoffs placed in their project's group, made if it has no topics; "Not in a project" stays last. Returns new
 * groups and leaves the ones given as they were.
 */
export function addHandoffs(groups: WorkGroup[], handoffs: HandoffInProject[]): WorkGroup[] {
  const out = groups.map((g) => ({ ...g, handoffs: [] as HandoffItem[] }))
  for (const { project, ...item } of handoffs) {
    let g = out.find((x) => (x.project?.id ?? '') === (project?.id ?? ''))
    if (!g) {
      g = { project, kind: null, glance: [], glanceFrom: null, rows: [], handoffs: [] }
      if (project) out.splice(out.findIndex((x) => !x.project) < 0 ? out.length : out.findIndex((x) => !x.project), 0, g)
      else out.push(g)
    }
    g.handoffs.push(item)
  }
  return out
}

/** One line of a group: a topic or a handoff. */
export type WorkEntry = { kind: 'topic'; item: WorkRowItem } | { kind: 'handoff'; item: HandoffItem }

const turnOf = (e: WorkEntry) => (e.kind === 'topic' ? yourTurn(e.item.topic) : e.item.peek.state === 'needsYou')
const atOf = (e: WorkEntry) => (e.kind === 'topic' ? e.item.topic.updatedAt : handoffAt(e.item.peek))

/** A group's topics and handoffs together: your turn first, then the newest; a tie keeps topics before handoffs. */
export function groupEntries(g: WorkGroup): WorkEntry[] {
  const all: WorkEntry[] = [...g.rows.map((item): WorkEntry => ({ kind: 'topic', item })), ...g.handoffs.map((item): WorkEntry => ({ kind: 'handoff', item }))]
  return all.sort((a, b) => Number(turnOf(b)) - Number(turnOf(a)) || atOf(b) - atOf(a))
}

/** "14 topics" for a header's right side: every row shown, a handoff counting as a topic. */
export const groupCount = (g: WorkGroup) => topicCount(g.rows.length + g.handoffs.length)

/** "coder is working", "coder and architect are working", "coder, architect and 1 more are working". */
export function liveWord(names: string[]): string {
  const n = [...new Set(names)]
  if (n.length === 1) return `${n[0]} is working`
  if (n.length === 2) return `${n[0]} and ${n[1]} are working`
  return `${n[0]}, ${n[1]} and ${n.length - 2} more are working`
}

export type RowState =
  | { kind: 'working'; live: string; line: string }
  | { kind: 'turn'; line: string }
  | { kind: 'done'; line: string }
  | { kind: 'stale'; line: string }
  | { kind: 'idle'; line: string }

const DAY = 86_400_000

/** A PR topic whose stops have all landed. */
const landed = (t: Topic) => t.stops.length > 0 && t.stops.every((s) => s.state === 'merged')

/**
 * The day an old ask was asked, as its row says it. The host gives no time for the ask, only the topic's: one that
 * moved in the last three days can't date the ask (a stale ask is older than that), so it says "earlier".
 */
function askedWord(at: number, now: number): string {
  if (now - at < 3 * DAY) return 'earlier'
  const start = new Date(now).setHours(0, 0, 0, 0)
  // The sentence is English, so the day is too.
  return new Date(at).toLocaleDateString('en-US', at >= start - 6 * DAY ? { weekday: 'long' } : { day: 'numeric', month: 'short' })
}

/**
 * The state a row shows: your turn when the topic has an ask (the ask is its line), working when an agent of it is at
 * work now (`workingNames`, from the stores), done when every PR of it merged, an ask over three days old as
 * "Asked Monday: …" (not your turn, not counted), else just the last line.
 */
export function rowState(t: Topic, workingNames: string[], now = Date.now()): RowState {
  const last = t.lastLine ?? ''
  if (t.ask) return { kind: 'turn', line: t.ask.text }
  if (workingNames.length) return { kind: 'working', live: liveWord(workingNames), line: last }
  if (landed(t)) return { kind: 'done', line: last }
  if (t.staleAsk) return { kind: 'stale', line: `Asked ${askedWord(t.updatedAt, now)}: ${t.staleAsk}` }
  return { kind: 'idle', line: last }
}

/** A handoff is on Work only while it needs the owner or is being worked on; sent, done and stopped stay in the asking chat. */
export const handoffShows = (p: Peek) => p.state === 'needsYou' || p.state === 'working'

/** A handoff's row state; `name` is the receiving agent. A tool row the worker is on is never shown, only its words. */
export function handoffState(p: Peek, name: string): RowState {
  const said = p.live?.kind === 'text' ? p.live.text : ''
  return p.state === 'needsYou' ? { kind: 'turn', line: said || `${name} needs you` } : { kind: 'working', live: liveWord([name]), line: said }
}

export const handoffTitle = (p: Peek, name: string) => p.brief?.split('\n').find((l) => l.trim()) ?? `Handoff to ${name}`
export const handoffAt = (p: Peek) => p.answeredMs ?? p.startedMs

/** A done topic leaves Work a day after it finished. The host gives no finish time, so the topic's last change stands for it. */
export const expired = (t: Topic, now: number) => !t.ask && landed(t) && now - t.updatedAt > DAY

/** Rows a project shows on Work: fewer under a glance, which stands in for the rest (iPhone's `homeLimit`, `boundLimit`). */
export const HOME_LIMIT = 6
export const BOUND_LIMIT = 3

/** A group as Work draws it: the rows it shows and the "N topics" of its header. */
export interface BoardGroup {
  project: { id: string; name: string } | null
  glance: WorkGroup['glance']
  entries: WorkEntry[]
  count: number
}

/**
 * What Work draws from the merged groups (iPhone's `WorkBoard.home`): projects with an ask first, then the newest,
 * "Not in a project" last; rows your turn first, then newest, six (three under a glance). A group with nothing left
 * to show is left out. A project's count is all its topics, the ones its page lists; "Not in a project" has no page,
 * so it counts the ones still on Work.
 */
export function workBoard(groups: WorkGroup[], now = Date.now()): BoardGroup[] {
  const out: (BoardGroup & { asked: boolean; newest: number })[] = []
  for (const g of groups) {
    const handoffs = g.handoffs.filter((h) => handoffShows(h.peek))
    const all = groupEntries({ ...g, rows: g.rows.filter((r) => !expired(r.topic, now)), handoffs })
    if (!all.length) continue
    out.push({
      project: g.project,
      glance: g.glance,
      entries: all.slice(0, g.glance.length ? BOUND_LIMIT : HOME_LIMIT),
      count: g.project ? g.rows.length + handoffs.length : all.length,
      asked: turnOf(all[0]),
      newest: Math.max(...all.map(atOf)),
    })
  }
  return out
    .sort((a, b) => Number(!a.project) - Number(!b.project) || Number(b.asked) - Number(a.asked) || b.newest - a.newest)
    .map(({ asked: _asked, newest: _newest, ...g }) => g)
}

/** One owned computer's last read of Work, as the page speaks of it. */
export interface ComputerRead {
  id: string
  name: string
  device?: string | null
  /** It has answered at least once (a host without Work counts, with nothing to show). */
  answered: boolean
  /** Its latest read didn't come back. */
  failed: boolean
  /** The last good read, in the app's clock. */
  readAt: number | null
}

export type WorkPhase = 'loading' | 'down' | 'empty' | 'list'

/**
 * What the page is: rows when there are any; the centred "didn't answer" when nothing was ever read and every computer
 * is silent; loading while none has answered; else empty.
 */
export function workPhase(reads: ComputerRead[], groups: number): WorkPhase {
  if (groups) return 'list'
  if (!reads.length || reads.some((r) => r.answered)) return 'empty'
  return reads.every((r) => r.failed) ? 'down' : 'loading'
}

/** "designer, coder and Jasmine", four at most. */
export function nameList(names: string[]): string {
  if (names.length > 4) return `${names.slice(0, 3).join(', ')} and ${names.length - 3} more`
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : (names[0] ?? '')
}

/** The footer's words for what the computers left out; null when they left out nothing. */
export function notShownWords(counts: { agentRunsWithoutYou: number; smallChats: number }[]): string | null {
  const runs = counts.reduce((n, c) => n + c.agentRunsWithoutYou, 0)
  const small = counts.reduce((n, c) => n + c.smallChats, 0)
  const parts = [
    runs ? `${runs} agent ${runs === 1 ? 'run' : 'runs'} without you` : '',
    small ? `${small} small ${small === 1 ? 'chat' : 'chats'}` : '',
  ].filter(Boolean)
  return parts.length ? `Not shown: ${parts.join(' · ')}` : null
}
