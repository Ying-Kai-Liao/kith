// Dev-only gallery of the Work view (`/work.html`): fake sections from two computers merged by project, and the empty
// state, with no host. Taken by tools/screens.mjs for the Screens run, light and dark. `?state=full|long|focus|empty|
// loading|error|down|files-full|files-none|files-many|files-failed|files-fetch|files-refused|files-folder` draws one state filling the
// window, to compare with the design. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { Peek } from '@shared/handoff-peek'
import type { Topic, WorkPart } from '../views/project/model'
import { addHandoffs, mergeWork, workBoard, type ComputerRead, type HandoffInProject, type WorkRowItem } from '../views/work/model'
import { rowTint } from '../views/work/Row'
import { WorkBody, type WorkBodyProps } from '../views/work/WorkView'
import type { WorkFiles } from '../views/work/FilesLine'
import { BOTS as bots, filesHost, KITH_FILES, KITH_LONG, PG_FILES } from './files-sample'
import '../views/chat-window.css'


const now = Date.now()
const MIN = 60_000
const HOUR = 60 * MIN
const topic = (id: string, title: string, agent: string, ago: number, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title, agents: [agent], kaiCount: 1, msgCount: 6, threadCount: 1, stops: [], updatedAt: now - ago, ...over }) as Topic
const asks = (text: string) => ({ ask: { text, entryId: 'e', chat: 'designer' } })
const merged = (n: number) => ({ kind: 'pr', stops: [{ n, state: 'merged' }], lastLine: `#${n} merged` })

const mac: WorkPart[] = [
  {
    project: { id: 'kith', name: 'Kith' },
    kind: { id: 'kith/release', title: 'Release' },
    glance: [{ type: 'progress', id: 'g', fallback: 'Release · 14 of 16 merged', label: 'Release', done: 14, total: 16, unit: 'merged' }],
    topics: [
      topic('t1', 'Onboarding welcome', 'designer', 2 * MIN, asks('Short intro or the long one?')),
      topic('t2', 'Room turns', 'coder', 10_000, { lastLine: '3 PRs merged' }),
      topic('t8', 'Memory model', 'architect', 3 * HOUR, { lastLine: 'Notes, links and who can read them.' }),
      topic('t9', 'Release notes 1.4', 'coder', 4 * HOUR, { lastLine: 'First draft is up.' }),
      topic('t10', 'Share switch', 'coder', 5 * HOUR, { lastLine: 'Checks are running.' }),
    ],
  },
  {
    project: null,
    topics: [
      topic('t7', 'Hobart weekend', 'personal', 50 * HOUR, { lastLine: 'Waits for MacBook Pro · 1 message' }),
      topic('t11', 'Year in photos', 'image', 5 * 24 * HOUR, { staleAsk: 'Cover photo or the collage?' }),
    ],
  },
] as unknown as WorkPart[]
const mini: WorkPart[] = [
  {
    project: { id: 'pg', name: 'Peace Guardian' },
    topics: [
      topic('t4', 'Booth flow for Friday', 'coder', 10_000, { lastLine: 'Jasmine asked at 12:40' }),
      topic('t5', 'Volunteer sign-up sheet', 'designer', 3 * HOUR, { lastLine: 'Two layouts are up: one page or a short form.' }),
      topic('t6', 'Landing hero', 'designer', 20 * HOUR, merged(2012)),
    ],
  },
] as unknown as WorkPart[]

/** A handoff waiting on the owner, in Kith: it reads like any topic. */
const handoff: HandoffInProject = {
  peek: { id: 'h1', state: 'needsYou', brief: 'Draw the empty Feed\nWith the page icon.', from: { agent: 'coder', person: null }, to: 'designer', crossed: false, thread: null, live: { kind: 'text', text: 'Keep the crew faces, or type only?' }, startedMs: now - 14 * MIN, answeredMs: null } as unknown as Peek,
  computerId: 'mac',
  project: { id: 'kith', name: 'Kith' },
}

const long: WorkPart[] = [
  {
    project: { id: 'pg', name: 'Peace Guardian' },
    topics: [
      topic('l1', 'Which of the two donation page headlines goes on the Friday poster', 'designer', 40 * MIN, asks('Pick one: “Every booth needs a guardian” or “Stand with us on Friday”')),
      topic('l2', 'Booth flow for Friday: printable QR sign, volunteer checklist and the thank-you email', 'coder', 10_000, { lastLine: 'Jasmine asked at 12:40' }),
      ...Array.from({ length: 21 }, (_, i) => topic(`l${i + 3}`, `Community garden newsletter, edition ${i + 1}`, 'designer', (i + 3) * HOUR, { lastLine: 'Draft is in the shared folder.' })),
    ],
  },
  ...mac.slice(0, 1),
] as unknown as WorkPart[]

const working = new Set(['t2', 't4', 'l2'])
const facts = (item: WorkRowItem) => {
  const bot = bots.get(item.topic.agents[0])
  const busy = working.has(item.topic.id) && !!bot
  return { bot, working: busy ? [bot!.name] : [], tint: busy ? rowTint(bot!) : undefined }
}
const boardOf = (sources: Parameters<typeof mergeWork>[0], handoffs: HandoffInProject[]) => workBoard(addHandoffs(mergeWork(sources), handoffs), now)

const full = boardOf([{ computerId: 'mac', sections: mac }, { computerId: 'mini', sections: mini }], [handoff])
const read = (over: Partial<ComputerRead> = {}): ComputerRead => ({ id: 'mac', name: 'Mac mini', device: 'macmini', answered: true, failed: false, readAt: now, ...over })
const at940 = new Date(now).setHours(9, 40, 0, 0)

const noop = () => {}
const base: Omit<WorkBodyProps, 'board' | 'reads' | 'notShown' | 'asks'> = {
  now, facts, blockHost: {}, openRow: noop, handoffBot: (h) => bots.get(h.peek.to), openHandoff: noop, openProject: noop, onReview: noop, onRetry: noop, onAsk: noop,
}
const strip = { count: 4, names: ['designer', 'coder', 'architect', 'Jasmine'], bots: ['designer', 'coder', 'architect'].map((n) => bots.get(n)!) }
const none = { count: 0, names: [] }
const shown = 'Not shown: 12 agent runs without you · 6 small chats'

const STATES: Record<string, Pick<WorkBodyProps, 'board' | 'reads' | 'notShown' | 'asks'>> = {
  full: { board: full, reads: [read()], notShown: shown, asks: strip },
  long: { board: boardOf([{ computerId: 'mac', sections: long }], []), reads: [read()], notShown: shown, asks: strip },
  focus: { board: full, reads: [read()], notShown: shown, asks: strip },
  empty: { board: [], reads: [read()], notShown: 'Not shown: 6 small chats', asks: none },
  loading: { board: [], reads: [read({ answered: false, readAt: null })], notShown: null, asks: strip },
  error: { board: full, reads: [read(), read({ id: 'pro', name: 'MacBook Pro', device: 'laptop', failed: true, readAt: at940 })], notShown: shown, asks: strip },
  down: { board: [], reads: [read({ answered: false, failed: true, readAt: null })], notShown: null, asks: none },
}

// The designer's work-files page (`?state=files-…`): its topics, with its files under them.
const designed: WorkPart[] = [
  {
    ...mac[0],
    topics: [
      topic('t1', 'Onboarding welcome', 'designer', 2 * MIN, asks('Short intro or the long one?')),
      topic('f2', 'Draw the empty Feed', 'designer', 14 * MIN, asks('Keep the crew faces, or type only?')),
      topic('t2', 'Room turns', 'coder', 10_000, { lastLine: '3 PRs merged' }),
    ],
  },
  { ...mini[0] },
  mac[1],
]
const designBoard = boardOf([{ computerId: 'mac', sections: designed }], []).map((g) => (g.project?.id === 'kith' ? { ...g, count: 6 } : g))
const line = (files: WorkFiles['files'], total: number, over: Partial<WorkFiles> = {}): WorkFiles => ({ files: files.slice(0, 3), total, asOf: null, ...over })
const lines = (kith: WorkFiles['files'] = KITH_FILES, over: Partial<WorkFiles> = {}) =>
  new Map([['kith', line(kith, 128, over)], ['pg', line(PG_FILES, 6, over)]])
const withFiles = (over: Partial<WorkBodyProps> = {}): Pick<WorkBodyProps, 'board' | 'reads' | 'notShown' | 'asks' | 'files' | 'filesHost'> =>
  ({ board: designBoard, reads: [read()], notShown: shown, asks: strip, files: lines(), filesHost: filesHost(), ...over })
Object.assign(STATES, {
  'files-full': withFiles(),
  'files-none': withFiles({ files: new Map() }),
  'files-many': withFiles({ files: lines(KITH_LONG) }),
  'files-failed': withFiles({ files: lines(KITH_FILES, { asOf: at940 }) }),
  'files-fetch': withFiles({ filesHost: filesHost({ 'kith-party-v2.mp4': 'getting', 'Booth loop 60s.mp4': 'failed' }) }),
  'files-refused': withFiles({ filesHost: filesHost({ 'kith-party-v2.mp4': 'refused' }) }),
  'files-folder': withFiles({ filesHost: filesHost({}, ['work-files']) }),
})

const Frame = ({ children, height }: { children: React.ReactNode; height: number | string }) => (
  <div style={{ display: 'flex', flexDirection: 'column', height, background: 'var(--background)', color: 'var(--kith-ink)', borderBottom: '1px solid var(--kith-line)' }}>{children}</div>
)
const one = STATES[new URLSearchParams(location.search).get('state') ?? '']

createRoot(document.getElementById('root')!).render(
  one ? (
    <Frame height="100vh"><WorkBody {...base} {...one} /></Frame>
  ) : (
    // One element, so tools/screens.mjs measures every frame.
    <div>
      <Frame height={900}><WorkBody {...base} {...STATES.full} /></Frame>
      <Frame height={900}><WorkBody {...base} {...STATES.error} /></Frame>
      <Frame height={600}><WorkBody {...base} {...STATES.empty} /></Frame>
      <Frame height={600}><WorkBody {...base} {...STATES.down} /></Frame>
    </div>
  ),
)
