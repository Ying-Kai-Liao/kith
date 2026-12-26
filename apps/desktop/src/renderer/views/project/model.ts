// What the owner's project page and Work's project groups read: pure, so a node test covers it without a screen.
import type { PageSection, ProjectPage, Received, WorkAsk, WorkSection, WorkTopic } from '../../../shared/host-contract.gen.ts'

export type Page = Received<ProjectPage>
export type Section = Received<PageSection>
export type Topic = Received<WorkTopic>
export type WorkPart = Received<WorkSection>

const DAY = 86_400_000
const HOUR = 3_600_000

/** The contract's time fields (`at`, `freshFor`, `failedAt`, topics' `updatedAt`) in ms since the epoch. The one place a unit fix goes. */
export const toMs = (v: number) => v

const hm = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })

/** A section's "as of": today "9:40", yesterday "Yesterday 9:40", within 6 days "Mon 9:40", older "2 Dec". */
export function clockWord(at: number, now = Date.now()): string {
  const ms = toMs(at)
  const start = new Date(now).setHours(0, 0, 0, 0)
  if (ms >= start) return hm(ms)
  if (ms >= start - DAY) return `Yesterday ${hm(ms)}`
  if (ms >= start - 6 * DAY) return `${new Date(ms).toLocaleDateString([], { weekday: 'short' })} ${hm(ms)}`
  return new Date(ms).toLocaleDateString([], { day: 'numeric', month: 'short' })
}

/** "2h ago", "3 d ago" for the refresh line. */
export function agoWord(at: number, now = Date.now()): string {
  const d = Math.max(0, now - toMs(at))
  if (d < 60_000) return 'just now'
  if (d < HOUR) return `${Math.floor(d / 60_000)}m ago`
  if (d < DAY) return `${Math.floor(d / HOUR)}h ago`
  return `${Math.floor(d / DAY)} d ago`
}

/** How long ago a topic moved, at a glance, on Work and the project page, in iPhone's words (`WorkTime.ago`): "now", "40m", "3h", "2d", "4 wk". */
export function ago(at: number, now = Date.now()): string {
  if (!at) return ''
  const d = Math.max(0, now - toMs(at))
  if (d < 60_000) return 'now'
  if (d < HOUR) return `${Math.floor(d / 60_000)}m`
  if (d < DAY) return `${Math.floor(d / HOUR)}h`
  if (d < 14 * DAY) return `${Math.floor(d / DAY)}d`
  return `${Math.floor(d / (7 * DAY))} wk`
}

/** Older than the section's `freshFor`. A section without both numbers is never stale. */
export const isStale = (s: Pick<Section, 'at' | 'freshFor'>, now = Date.now()) =>
  s.at != null && s.freshFor != null && now - toMs(s.at) > toMs(s.freshFor)

/** The right side of a section's title: "as of <time>" when stale, else nothing. */
export const asOfWord = (s: Pick<Section, 'at' | 'freshFor'>, now = Date.now()) => (s.at != null && isStale(s, now) ? `as of ${clockWord(s.at, now)}` : null)

/** "Couldn't refresh · 2h ago" when the last fill failed. */
export const failedWord = (s: Pick<Section, 'failedAt'>, now = Date.now()) => (s.failedAt ? `Couldn't refresh · ${agoWord(s.failedAt, now)}` : null)

/** What a page draws, in the kind's order: sections of blocks for the page. A `glance` section is Work's and a place or source this app doesn't know is skipped; a section with nothing to say is left out. */
export function pageSections(page: Page): Section[] {
  return page.sections.filter((s) => {
    if (s.place !== 'page' || s.source !== 'blocks') return false
    return s.state === 'filled' ? (s.blocks?.length ?? 0) > 0 || !!s.empty : !!s.empty
  })
}

/** The blocks a section shows: its own when filled, else none (the kind's `empty` sentence shows instead). */
export const sectionBlocks = (s: Section) => (s.state === 'filled' ? (s.blocks ?? []) : [])

/** The page to draw out of each computer's answer: the bound ones, the highest `rev` wins, the earlier computer on a tie. Nothing bound is the unbound page. */
export function choosePage<T extends { page: Page | null }>(answers: T[]): T | null {
  let best: T | null = null
  for (const a of answers) if (a.page?.bound && (!best || a.page.rev > best.page!.rev)) best = a
  return best
}

/** "Release template · coder fills it after each merge". The name is the agent's display name, built here, never written by a fill. */
export function footerLine(page: Page, agentName: string | null): string {
  const who = agentName ? ` · ${agentName} fills it${page.when ? ` ${page.when}` : ''}` : ''
  return `${page.kind.title} template${who}`
}

/** The bar's faces: the filler first, then the agents of the topics by most recent, three at most, no repeats. */
export function barAgents(page: Page | null, topics: Topic[]): string[] {
  const recent = [...topics].sort((a, b) => b.updatedAt - a.updatedAt).flatMap((t) => [...t.agents].reverse())
  return [...new Set([...(page?.agent ? [page.agent] : []), ...recent])].slice(0, 3)
}

export interface ProjectEntry {
  id: string
  name: string
  /** The kind's title when the project is bound to one. */
  kind: string | null
  detail: string
  topics: number
}

export const topicCount = (n: number) => `${n} ${n === 1 ? 'topic' : 'topics'}`

/** A row per project that has topics. A bound one reads "Release · <first glance block's fallback>". */
export function projectsOf(sections: WorkPart[]): ProjectEntry[] {
  const out: ProjectEntry[] = []
  for (const s of sections) {
    if (!s.project || !s.topics.length) continue
    const glance = s.glance?.[0]?.fallback
    out.push({
      id: s.project.id,
      name: s.project.name,
      kind: s.kind?.title ?? null,
      detail: s.kind ? (glance ? `${s.kind.title} · ${glance}` : s.kind.title) : topicCount(s.topics.length),
      topics: s.topics.length,
    })
  }
  return out
}

export interface TopicGroup {
  title: string
  topics: Topic[]
}

/** Rows on the list before "Load more topics", and how many each press adds. */
export const PAGE_SIZE = 12
/** Topics the bound page's Topics section shows. */
export const PAGE_TOPICS = 6
/** Asks the bound page's "Waiting on you" shows before "N more". */
export const ASKS_SHOWN = 3

export const isYourTurn = (t: Topic) => !!t.ask

const newest = (a: Topic, b: Topic) => b.updatedAt - a.updatedAt

/**
 * The unbound page: topics with an ask, the rest from the last three days, then everything older. A stale ask is not an
 * ask (the host sends it as `staleAsk`). A search keeps the topics whose title, ask or project name contain it, in one group.
 */
export function groupTopics(topics: Topic[], now = Date.now(), query = ''): TopicGroup[] {
  const q = query.trim().toLowerCase()
  if (q) {
    const hit = topics.filter((t) => [t.title, t.ask?.text ?? '', t.project?.name ?? ''].some((s) => s.toLowerCase().includes(q)))
    return hit.length ? [{ title: 'Results', topics: [...hit].sort(newest) }] : []
  }
  const recent = (t: Topic) => now - toMs(t.updatedAt) < 3 * DAY
  const rest = topics.filter((t) => !isYourTurn(t))
  const earlier = rest.filter((t) => !recent(t)).sort(newest)
  return [
    { title: 'Your turn', topics: topics.filter(isYourTurn).sort(newest) },
    { title: 'Last 3 days', topics: rest.filter(recent).sort(newest) },
    { title: `Earlier · ${earlier.length}`, topics: earlier },
  ].filter((g) => g.topics.length)
}

/** The first `shown` topics over all the groups, each group cut where the count runs out. */
export function limitGroups(groups: TopicGroup[], shown: number): TopicGroup[] {
  let left = shown
  const out: TopicGroup[] = []
  for (const g of groups) {
    if (left <= 0) break
    out.push({ ...g, topics: g.topics.slice(0, left) })
    left -= g.topics.length
  }
  return out
}

/** The bound page's Topics: an ask first, then newest, six of them. */
export const pageTopics = (topics: Topic[]) => [...topics].sort((a, b) => Number(isYourTurn(b)) - Number(isYourTurn(a)) || newest(a, b)).slice(0, PAGE_TOPICS)

/** The project's open questions, as the host's Your-turn topics carry them. */
export const asksOf = (topics: Topic[]): { topic: Topic; ask: Received<WorkAsk> }[] =>
  topics.filter(isYourTurn).sort(newest).map((topic) => ({ topic, ask: topic.ask! }))
