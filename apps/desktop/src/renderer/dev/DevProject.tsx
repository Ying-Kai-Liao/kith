// Dev only: reached through dev/project.tsx under import.meta.env.DEV. Never imported by the app.
import { useState } from 'react'
import { receive } from '../../shared/host-contract.gen.ts'
import { normalizeBot } from '@shared/models'
import type { BotStore } from '../store/bot-store'
import { faceOfBot } from '../views/project/agents'
import { Hairline } from '../components/Controls'
import { Bar, Dock } from '../views/project/Frame'
import { ProjectPageBody, TopicsSection, type PageHost, type Who } from '../views/project/ProjectPage'
import { TopicList, type TopicItem } from '../views/project/TopicList'
import { arrowNav, SkeletonRows } from '../views/work/Row'
import { AllFiles, FilesSection } from '../views/project/FilesSection'
import { BOTS, DAY, filesHost, HOUR, KITH_FILES, MIN, PG_FILES } from './files-sample'
import type { Page, Topic } from '../views/project/model'
import '../views/chat-window.css'
import '../views/project/project.css'

interface KindFile {
  title: string
  when: string
  sections: { id: string; title: string; place: string; empty?: string }[]
}

const NAMES = ['coder', 'builder', 'devops', 'designer']
const bots = new Map(NAMES.map((n) => [n, normalizeBot({ id: n, name: n, avatarSource: `crew:${n}` })]))
// One agent at work, so the gallery shows a working row.
bots.set('coder', { ...bots.get('coder')!, workingLanes: [{ chat: 'coder', thread: 'p1' }] })
const store = { bots } as unknown as BotStore
const who = (agent: string): Who | undefined => {
  const bot = bots.get(agent)
  return bot ? { name: bot.name, ...faceOfBot(bot) } : undefined
}

const now = Date.now()
const topic = (id: string, title: string, agents: string[], ago: number, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title, agents, kaiCount: 1, msgCount: 6, threadCount: 1, stops: [], updatedAt: now - ago, lastLine: 'Merged and the build is green.', ...over }) as Topic
const TOPICS: Topic[] = [
  topic('t0', 'Onboarding welcome', ['designer'], 2 * 60_000, { ask: { text: 'Short intro or the long one?', entryId: 'e0', chat: 'designer' } }),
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

/** The unbound page's project: the design's Peace Guardian. */
const PLAIN_TOPICS: TopicItem[] = [
  topic('p1', 'Booth flow for Friday', ['coder'], 10_000, { lastLine: 'Jasmine asked at 12:40' }),
  topic('p2', 'Volunteer sign-up sheet', ['designer'], 3 * 3_600_000, { lastLine: 'Two layouts are up: one page or a short form.' }),
  topic('p3', 'Landing hero', ['designer'], 4 * 86_400_000, { kind: 'pr', stops: [{ n: 2012, state: 'merged' }], lastLine: '#2012 merged' }),
].map((t) => ({ topic: t, store }))

/** `?page=bound|plain|loading`: one page in its frame, filling the window, to compare with the design. */
function Framed({ kind, page }: { kind: string; page: Page }) {
  const plain = kind === 'plain'
  const name = plain ? 'Peace Guardian' : 'Kith'
  const faces = plain ? [] : ['coder', 'designer', 'builder'].map((n) => who(n)!)
  return (
    <div className="pj-view" style={{ height: '100vh', color: 'var(--kith-ink)' }}>
      <Bar name={name} line={plain ? '3 topics' : 'Release'} faces={faces} menu={() => []} onBack={() => {}} />
      <div className="pj-scroll">
        {plain ? (
          <div className="pj-page"><TopicList items={PLAIN_TOPICS} open={() => {}} now={now} /></div>
        ) : kind === 'loading' ? (
          <div className="pj-page">
            <div className="pj-skeleton"><i className="wk-skel wk-skel-title" style={{ width: 96 }} /><SkeletonRows n={2} /></div>
            <TopicsSection topics={items} host={host()} />
          </div>
        ) : (
          <ProjectPageBody page={page} topics={items} host={host()} asksOpen={false} showAsks={() => {}} />
        )}
      </div>
      <Dock project="kith" to={null} placeholder={`Ask about ${name}…`} onSent={() => {}} />
    </div>
  )
}

const designTopic = (id: string, title: string, agent: string, ago: number, over: Partial<Topic> = {}): TopicItem =>
  ({ topic: topic(id, title, [agent], ago, over), store: filesStore })
const filesStore = { bots: BOTS } as unknown as BotStore
const KITH_TOPICS: TopicItem[] = [
  designTopic('k1', 'Onboarding welcome', 'designer', 2 * MIN, { ask: { text: 'Short intro or the long one?', entryId: 'e', chat: 'designer' } }),
  designTopic('k2', 'Draw the empty Feed', 'designer', 14 * MIN, { ask: { text: 'Keep the crew faces, or type only?', entryId: 'e', chat: 'designer' } }),
  designTopic('k3', 'Room turns', 'coder', 3 * HOUR, { lastLine: '3 PRs merged' }),
  designTopic('k4', 'Release notes 1.4', 'coder', 4 * HOUR, { lastLine: 'First draft is up.' }),
  designTopic('k5', 'Memory model', 'architect', 5 * HOUR, { lastLine: 'Notes, links and who can read them.' }),
  designTopic('k6', 'Group catch-up', 'designer', DAY, { kind: 'pr', stops: [{ n: 2231, state: 'merged' }], lastLine: '#2231 merged' }),
]

/** `?page=files-…`: the designer's work-files project pages. */
function FilesPage({ state, page }: { state: string; page: Page }) {
  const [all, setAll] = useState(state === 'all')
  const plain = !['bound', 'loading', 'failed', 'stale', 'headfocus', 'all'].includes(state)
  const name = plain ? 'Peace Guardian' : 'Kith'
  const files = plain ? PG_FILES : KITH_FILES
  const fake = filesHost(
    state === 'fetch' ? { 'Booth loop 60s.mp4': 'getting', 'donation-poster.png': 'failed' } : state === 'refused' ? { 'Booth loop 60s.mp4': 'refused' } : {},
    state === 'folder' ? ['booth-flow'] : [],
  )
  const section = (
    <FilesSection
      project="p"
      state={{
        files: ['loading', 'failed', 'none'].includes(state) ? [] : files,
        total: plain ? 6 : 128,
        loading: state === 'loading',
        failed: state === 'failed' || state === 'stale',
        asOf: state === 'stale' ? new Date(now).setHours(9, 40) : null,
        partial: false,
      }}
      host={fake}
      now={now}
      onAll={() => setAll(true)}
      onRetry={() => {}}
    />
  )
  const faces = plain || all ? [] : ['coder', 'designer', 'architect'].map((n) => ({ name: n, ...faceOfBot(BOTS.get(n)!) }))
  return (
    <div className="pj-view" style={{ height: '100vh', color: 'var(--kith-ink)' }}>
      <Bar name={name} line={all ? 'All files' : plain ? '3 topics' : 'Release'} faces={faces} menu={() => []} onBack={() => setAll(false)} />
      <div className="pj-scroll" onKeyDown={arrowNav}>
        {all ? (
          <div className="pj-page"><AllFiles project="p" files={files} host={fake} now={now} /></div>
        ) : plain ? (
          <div className="pj-page">
            <TopicList items={PLAIN_TOPICS} open={() => {}} now={now} />
            {section}
          </div>
        ) : (
          <ProjectPageBody page={page} topics={KITH_TOPICS} host={host()} asksOpen={false} showAsks={() => {}} files={section} />
        )}
      </div>
      <Dock project="p" to={null} placeholder={`Ask about ${name}…`} onSent={() => {}} />
    </div>
  )
}

export function DevProject({ sample, kind }: { sample: Record<string, unknown[]>; kind: KindFile }) {
  const q = new URLSearchParams(location.search)
  const page = releasePage(sample, kind, q.has('states'))
  const framed = q.get('page')
  if (framed?.startsWith('files-')) return <FilesPage state={framed.slice(6)} page={page} />
  if (framed) return <Framed kind={framed} page={page} />
  return (
    <div style={{ background: 'var(--background)', color: 'var(--kith-ink)', height: '100vh', overflowY: 'auto' }}>
      <div style={{ maxWidth: 680 + 80, margin: '0 auto' }}>
        <ProjectPageBody page={page} topics={items} host={host()} asksOpen={false} showAsks={() => {}} />
        <Hairline />
        <div className="pj-page"><TopicList items={items} open={() => {}} now={now} /></div>
      </div>
    </div>
  )
}
