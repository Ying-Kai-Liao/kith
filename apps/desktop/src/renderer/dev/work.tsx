// Dev-only gallery of the Work view (`/work.html`): fake sections from two computers merged by project, and the empty
// state, with no host. Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot, type Bot } from '@shared/models'
import type { Topic, WorkPart } from '../views/project/model'
import type { Peek } from '@shared/handoff-peek'
import { addHandoffs, mergeWork, type WorkRowItem } from '../views/work/model'
import { WorkBody } from '../views/work/WorkView'
import '../views/project/project.css'
import '../views/chat-window.css'

const NAMES = ['coder', 'designer', 'architect', 'devops', 'personal']
const bots = new Map<string, Bot>(NAMES.map((n) => [n, normalizeBot({ id: n, name: n, avatarSource: `crew:${n}` })]))

const now = Date.now()
const MIN = 60_000
const topic = (id: string, title: string, agent: string, ago: number, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title, agents: [agent], kaiCount: 1, msgCount: 6, threadCount: 1, stops: [], updatedAt: now - ago, ...over }) as Topic

const mac: WorkPart[] = [
  {
    project: { id: 'kith', name: 'Kith' },
    kind: { id: 'kith/release', title: 'Release' },
    glance: [{ type: 'progress', id: 'g', fallback: 'Release · 14 of 16 merged', label: 'Release', done: 14, total: 16, unit: 'merged' }],
    topics: [
      topic('t1', 'Memory model', 'architect', 60 * MIN, { lastLine: 'Notes, links and who can read them.' }),
      topic('t2', 'Room turns', 'coder', 1 * MIN, { lastLine: '3 PRs merged' }),
      topic('t3', 'Onboarding welcome', 'designer', 2 * MIN, { ask: { text: 'Short intro or the long one?', entryId: 'e', chat: 'designer' } }),
    ],
  },
  { project: null, topics: [topic('t7', 'Hobart weekend', 'personal', 26 * 60 * MIN, { lastLine: 'Waits for MacBook Pro · 1 message' })] },
] as unknown as WorkPart[]
const mini: WorkPart[] = [
  {
    project: { id: 'kith', name: 'Kith' },
    topics: [
      topic('t4', 'Owner permit entry', 'coder', 3 * 60 * MIN, { kind: 'pr', stops: [{ n: 2016, state: 'merged' }], lastLine: 'merged #2016' }),
    ],
  },
  {
    project: { id: 'pg', name: 'Peace Guardian' },
    topics: [
      topic('t5', 'Booth flow for Friday', 'coder', 5 * MIN, { lastLine: 'Jasmine asked at 12:40' }),
      topic('t6', 'Landing hero', 'designer', 30 * 60 * MIN, { kind: 'pr', stops: [{ n: 2012, state: 'merged' }], lastLine: 'merged #2012' }),
    ],
  },
] as unknown as WorkPart[]

const working = new Set(['t2', 't5'])
const facts = (item: WorkRowItem) => {
  const bot = bots.get(item.topic.agents[0])
  return { bot, working: working.has(item.topic.id) && bot ? [bot.name] : [] }
}
const noop = () => {}
const props = { facts, blockHost: {}, openRow: noop, handoffBot: (h: { peek: Peek }) => bots.get(h.peek.to), openHandoff: noop, openProject: noop, onReview: noop }
/** One handoff waiting on the owner, in the Kith project: coder asked designer. */
const handoff = {
  peek: { id: 'h1', state: 'needsYou', brief: 'Draw the empty Feed\nWith the page icon.', from: { agent: 'coder', person: null }, to: 'designer', crossed: false, thread: null, live: null, startedMs: now - 4 * MIN, answeredMs: null } as unknown as Peek,
  computerId: 'mac',
  project: { id: 'kith', name: 'Kith' },
}

const Frame = ({ children }: { children: React.ReactNode }) => (
  <div style={{ display: 'flex', flexDirection: 'column', height: 900, background: 'var(--background)', color: 'var(--kith-ink)', borderBottom: '1px solid var(--kith-line)' }}>{children}</div>
)

createRoot(document.getElementById('root')!).render(
  <>
    <Frame>
      <WorkBody {...props} loaded groups={addHandoffs(mergeWork([{ computerId: 'mac', sections: mac }, { computerId: 'mini', sections: mini }]), [handoff])} asks={{ count: 4, names: ['designer', 'coder', 'architect', 'devops'], bots: ['designer', 'coder', 'architect', 'devops'].map((n) => bots.get(n)!) }} />
    </Frame>
    <Frame>
      <WorkBody {...props} loaded groups={[]} asks={{ count: 0, names: [] }} />
    </Frame>
  </>,
)
