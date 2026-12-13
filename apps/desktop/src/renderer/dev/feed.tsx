// Dev-only gallery of the Feed in the main pane (`/feed.html`; the Screens run shoots it, light and dark): the asks
// first (the at-limit card, a question with its buttons, the folded "more asks" row), then posts of every kind the
// host sends, and the empty Feed. A real store that never connects, filled by hand: no host. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { buildBoard } from '@shared/board'
import { normalizeBot, type Entry } from '@shared/models'
import { BotStore } from '../store/bot-store'
import type { FeedPost } from '../store/feed-posts'
import { FeedView } from '../views/feed/FeedView'
// ChatWindow imports these in the app; without them the cards and the menu are unstyled.
import '../views/thread/chat-controls.css'

const NOW = Date.now()
const MIN = 60_000

const agent = (id: string, name: string, color: string) =>
  normalizeBot({ id, hqAgent: id, name, description: name, backend: 'claude', avatarColor: `kith:${color}`, avatarSource: `crew:${id}` })
const designer = agent('designer', 'designer', 'apricot')
const coder = agent('coder', 'coder', 'sky')
const architect = agent('architect', 'architect', 'green')
const devops = agent('devops', 'devops', 'orchid')

const entry = (id: string, botId: string, data: object, over: Partial<Entry> = {}): Entry =>
  ({ id, seq: 1, botId, rev: 1, kind: 'permission', turn: 1, createdAt: NOW - 20 * MIN, updatedAt: NOW - 20 * MIN, ...over, data }) as unknown as Entry

const options = (...names: string[]) => names.map((name, i) => ({ optionId: `o${i}`, name, kind: i === 0 ? 'allow_once' : 'allow_always' }))
const question = entry('q1', 'designer', { status: 'pending', canAnswer: true, title: 'Short intro or the long one?', agent: 'designer', toolKind: 'other', toolName: 'AskUserQuestion', options: options('Short intro', 'Long intro') }, { threadId: 't1' })
const run = entry('q2', 'coder', { status: 'pending', canAnswer: true, title: 'Run npm test', command: 'npm test', agent: 'coder', toolKind: 'execute', options: options('Allow', 'Always allow') })
const folder = entry('q3', 'architect', { status: 'pending', canAnswer: true, title: 'Read the shared folder', agent: 'architect', toolKind: 'read', options: options('Allow', 'Deny') })
const limit = entry(
  'q0',
  'architect',
  {
    status: 'pending',
    canAnswer: true,
    title: 'architect used its $100 for December. One run is waiting.',
    agent: 'architect',
    toolKind: 'other',
    limit: { kind: 'agent', agent: 'architect', spent: 101.4, limit: 100, month: 'December', perRun: 3, raiseTo: 150, at: 'ask' },
    options: [
      { optionId: 'allow', name: 'Allow this run', kind: 'allow_once' },
      { optionId: 'raise', name: 'Raise to $150', kind: 'allow_always' },
      { optionId: 'stop', name: 'Stop', kind: 'reject_once' },
    ],
  },
  { createdAt: NOW - 30 * MIN },
)
const onboarding = entry('t1', 'designer', { text: 'Onboarding', task: true }, { kind: 'user' })

const post = (id: string, agentId: string, kind: string, title: string, line: string, mins: number, over: Partial<FeedPost> = {}): FeedPost =>
  ({ id, rev: 1, agent: agentId, kind, title, line, attachment: null, items: [], factAt: NOW, streak: 0, source: { chat: agentId }, by: agentId, createdAt: NOW - mins * MIN, updatedAt: NOW - mins * MIN, liked: false, hidden: false, ...over }) as FeedPost

const posts: FeedPost[] = [
  post('p1', 'coder', 'merges', 'Merged 3 today', 'Room turns no longer get stuck after a reload.', 25, {
    items: [{ id: '2001', title: 'Room turn wedge' }, { id: '2013', title: 'ask_agent tool for boxed runs' }, { id: '2016', title: 'Permit entry for 1:1 chats' }, { id: '2018', title: 'Page post file read' }],
  }),
  post('p2', 'architect', 'page', '2 high, 2 medium', "Group rooms load each agent's own project files for everyone in the room.", 60, {
    attachment: { type: 'page', file: { id: 'f1', name: 'kith-review.html', size: 4200 }, shot: null },
    source: { chat: 'architect', thread: null, entry: 'e9' },
  }),
  post('p3', 'devops', 'number', 'CI got much faster today', 'Median desktop job, last 7 days.', 150, {
    source: { chat: 'designer', thread: 't1', entry: null }, attachment: { type: 'number', value: 7.5, unit: 'min', delta: -4.2, tone: 'good' } }),
  post('p4', 'devops', 'failing', 'Nightly backup failed 3 times', 'The disk is nearly full.', 300, { streak: 3, items: [{ id: 'r1', at: 1, ok: false }, { id: 'r2', at: 2, ok: false }, { id: 'r3', at: 3, ok: false }, { id: 'r4', at: 4, ok: true }] }),
  post('p5', 'designer', 'page', 'Feed spec', 'Mac and iOS share one card.', 400, { attachment: { type: 'link', url: 'https://claude.ai/public/artifacts/feed-spec' } }),
  post('p6', 'coder', 'file', 'Release notes', 'The draft for this week.', 600, { attachment: { type: 'file', file: { id: 'f2', name: 'notes.md', size: 1800 } } }),
  post('p7', 'architect', 'blocks', 'Spend this month', 'Coder leads.', 900, {
    attachment: { type: 'blocks', twin: 'Spend: coder $188, video $74.', blocks: [{ id: 'b0', type: 'facts', fallback: 'Spend: coder $188, video $74.', items: [{ label: 'coder', value: '$188' }, { label: 'video', value: '$74' }] }] },
  }),
  post('p8', 'designer', 'hologram', 'A kind from a newer host', 'It shows as a plain card.', 1200, { attachment: { type: 'hologram' } }),
]

/** A real store that never connects (`ready()` waits, then fails), so reads stay empty and what is set here stays. */
function demoStore(entries: [string, Entry[]][], list: FeedPost[]) {
  const store = new BotStore({ id: 'mac-1', name: 'Mac mini', signKey: '', urls: [] }, true, () => { throw new Error('demo') }, 'dev')
  store.bots = new Map([designer, coder, architect, devops].map((b) => [b.id, b]))
  store.entries = new Map(entries)
  store.feedPosts.posts = list
  store.feedPosts.tried = true
  store.feedPosts.loaded = true
  return store
}

const boardOf = (stores: BotStore[]) =>
  buildBoard(stores.map((store) => ({ id: store.computer.id, hostName: store.hostName, bots: store.roster, entries: store.entries, guestPrompts: store.guestPrompts })))

const Scene = ({ stores, title }: { stores: BotStore[]; title: string }) => (
  <section style={{ margin: '0 0 24px', background: 'var(--background)', color: 'var(--kith-ink)' }}>
    <div className="kith-text-label" style={{ color: 'var(--kith-muted)', padding: '16px 24px 0' }}>{title.toUpperCase()}</div>
    <div style={{ display: 'flex', flexDirection: 'column', height: 'auto' }}>
      <FeedView board={boardOf(stores)} stores={stores} open={() => {}} />
    </div>
  </section>
)

const full = demoStore([['designer', [onboarding, question]], ['coder', [run]], ['architect', [limit, folder]]], posts)
const quiet = demoStore([], posts.slice(0, 2))
const empty = demoStore([], [])

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)' }}>
    <Scene stores={[full]} title="Asks, then posts" />
    <Scene stores={[quiet]} title="Posts only" />
    <Scene stores={[empty]} title="Nothing new" />
  </div>,
)
