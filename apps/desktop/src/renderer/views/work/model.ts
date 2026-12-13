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
const atOf = (e: WorkEntry) => (e.kind === 'topic' ? e.item.topic.updatedAt : (e.item.peek.answeredMs ?? e.item.peek.startedMs))

/** A group's topics and handoffs together: your turn first, then the newest; a tie keeps topics before handoffs. */
export function groupEntries(g: WorkGroup): WorkEntry[] {
  const all: WorkEntry[] = [...g.rows.map((item): WorkEntry => ({ kind: 'topic', item })), ...g.handoffs.map((item): WorkEntry => ({ kind: 'handoff', item }))]
  return all.sort((a, b) => Number(turnOf(b)) - Number(turnOf(a)) || atOf(b) - atOf(a))
}

/** "14 topics" for a header's right side; a project with only handoffs counts those. */
export const groupCount = (g: WorkGroup) => (g.rows.length || !g.handoffs.length ? topicCount(g.rows.length) : `${g.handoffs.length} ${g.handoffs.length === 1 ? 'handoff' : 'handoffs'}`)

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
  | { kind: 'idle'; line: string }

/** A PR topic whose stops have all landed. */
const landed = (t: Topic) => t.stops.length > 0 && t.stops.every((s) => s.state === 'merged')

/**
 * The state a row shows: your turn when the topic has an ask (the ask is its line), working when an agent of it is at
 * work now (`workingNames`, from the stores), done when every PR of it merged, else just the last line.
 */
export function rowState(t: Topic, workingNames: string[]): RowState {
  const last = t.lastLine ?? ''
  if (t.ask) return { kind: 'turn', line: t.ask.text }
  if (workingNames.length) return { kind: 'working', live: liveWord(workingNames), line: last }
  if (landed(t)) return { kind: 'done', line: last }
  return { kind: 'idle', line: last }
}
