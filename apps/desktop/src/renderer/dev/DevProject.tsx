// Dev only: reached through dev/project.tsx under import.meta.env.DEV. Never imported by the app.
import { receive } from '../../shared/host-contract.gen.ts'
import { normalizeBot } from '@shared/models'
import type { BotStore } from '../store/bot-store'
import { faceOfBot } from '../views/project/agents'
import { Hairline } from '../components/Controls'
import { ProjectPageBody, type PageHost, type Who } from '../views/project/ProjectPage'
import { TopicList, type TopicItem } from '../views/project/TopicList'
import type { Page, Topic, WorkPart } from '../views/project/model'
import { AppContext } from '../store/context'
import type { AppModel } from '../store/app-model'
import { Projects } from '../views/crew/BoardList'
import { Bar } from '../views/project/ProjectView'
import '../views/crew/crew-sidebar.css'
import '../views/chat-window.css'
import '../views/project/project.css'

interface KindFile {
  title: string
  when: string
  sections: { id: string; title: string; place: string; empty?: string }[]
}

const NAMES = ['coder', 'builder', 'devops', 'designer']
const bots = new Map(NAMES.map((n) => [n, normalizeBot({ id: n, name: n, avatarSource: `crew:${n}` })]))
const store = { bots } as unknown as BotStore
const who = (agent: string): Who | undefined => {
  const bot = bots.get(agent)
  return bot ? { name: bot.name, ...faceOfBot(bot) } : undefined
}

const now = Date.now()
const topic = (id: string, title: string, agents: string[], ago: number, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title, agents, kaiCount: 1, msgCount: 6, threadCount: 1, stops: [], updatedAt: now - ago, lastLine: 'Merged and the build is green.', ...over }) as Topic
const TOPICS: Topic[] = [
  topic('t1', 'Ship 0.1.5', ['builder', 'coder'], 12 * 60_000, { ask: { text: 'Ship tonight or tomorrow?', entryId: 'e', chat: 'coder' } }),
  topic('t2', 'Share sheet', ['coder'], 3_600_000, { lastLine: 'coder: budget field' }),
  topic('t3', 'Project page spec', ['designer'], 5 * 3_600_000, { lastLine: 'designer: states' }),
  topic('t4', 'Extensions catalogue', ['devops'], 30 * 3_600_000),
  topic('t5', 'Room seat after a rename', ['coder'], 2 * 86_400_000),
  topic('t6', 'Topic dividers', ['builder'], 2.5 * 86_400_000),
  topic('t7', 'Old release notes', ['coder'], 9 * 86_400_000),
  topic('t8', 'Cloud deploy', ['devops'], 12 * 86_400_000),
]
const items: TopicItem[] = TOPICS.map((t) => ({ topic: t, store }))

const host = (): PageHost => ({
  who,
  blockHost: { resolveAgent: (a) => who(a), onOpen: () => {} },
  now,
  openTopic: () => {},
  openAsk: () => {},
  allTopics: () => {},
  reload: () => {},
})

/** The Release kind's page, filled from its sample; `states` makes one section stale and another fail to refresh. */
function releasePage(sample: Record<string, unknown[]>, kind: KindFile, states: boolean): Page {
  return receive('ProjectPage', {
    project: { id: 'kith', name: 'Kith' },
    kind: { id: 'kith/release', title: kind.title },
    when: kind.when,
    bound: true,
    rev: 1,
    agent: 'coder',
    sections: kind.sections
      .filter((s) => s.place === 'page')
      .map((s) => ({
        id: s.id,
        title: s.title,
        place: 'page',
        source: 'blocks',
        state: 'filled',
        at: now - (states && s.id === 'checks' ? 3 * 3_600_000 : 600_000),
        freshFor: 3_600_000,
        failedAt: states && s.id === 'released' ? now - 2 * 3_600_000 : undefined,
        new: states && s.id === 'changes' ? true : undefined,
        blocks: (sample[s.id] ?? []).map((b, i) => ({ id: `${s.id}-${i}`, fallback: s.title, ...(b as object) })),
      })),
  }) as Page
}

export function DevProject({ sample, kind }: { sample: Record<string, unknown[]>; kind: KindFile }) {
  const q = new URLSearchParams(location.search)
  const page = releasePage(sample, kind, q.has('states'))
  if (q.get('view') === 'desk') return <Desk page={page} />
  return (
    <div style={{ background: 'var(--background)', color: 'var(--kith-ink)', height: '100vh', overflowY: 'auto' }}>
      <div style={{ maxWidth: 720 + 88, margin: '0 auto' }}>
        <ProjectPageBody page={page} topics={items} host={host()} asksOpen={false} showAsks={() => {}} />
        <Hairline />
        <div className="pj-page"><TopicList items={items} open={() => {}} now={now} /></div>
      </div>
    </div>
  )
}

/** Board's Projects section beside the page in the main pane, as `desk.png` draws it (`?view=desk`). Fake store and app, no host. */
function Desk({ page }: { page: Page }) {
  const sections = [
    { project: { id: 'kith', name: 'Kith' }, topics: TOPICS, kind: { id: 'kith/release', title: 'Release' }, glance: [{ type: 'progress', id: 'g', fallback: '14 of 16 merged' }] },
    { project: { id: 'taipei', name: 'Taipei' }, topics: TOPICS.slice(0, 1) },
  ] as unknown as WorkPart[]
  const fake = { isOwner: true, computer: { id: 'mac' }, subscribe: () => () => {}, getVersion: () => 0, workProjects: { sections, load: async () => {} } } as unknown as BotStore
  const app = { project: { id: 'kith', name: 'Kith' }, openProject: () => {}, subscribe: () => () => {}, getVersion: () => 0 } as unknown as AppModel
  return (
    <AppContext.Provider value={app}>
      <div style={{ display: 'flex', height: '100vh', background: 'var(--background)', color: 'var(--kith-ink)' }}>
        <aside className="sidebar" style={{ width: 300 }}>
          <div className="cs-board"><Projects stores={[fake]} /></div>
        </aside>
        <main className="pj-view" style={{ position: 'relative' }}>
          <Bar name="Kith" line="Release" faces={['coder', 'builder', 'devops'].map((n) => who(n)!)} menu={() => []} />
          <div className="pj-scroll"><ProjectPageBody page={page} topics={items} host={host()} asksOpen={false} showAsks={() => {}} /></div>
        </main>
      </div>
    </AppContext.Provider>
  )
}
