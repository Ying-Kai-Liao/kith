// Dev-only gallery of a group's roles and routines (`/group-routines.html`; the Screens run shoots it in light and dark).
// The owner's group info with lab holding Researcher and coder Lead. `?scene=` picks what shows:
//   (none)   group info: the role lines, the Routines section
//   nobody   Researcher has no holder: its row among the agents and its routine's line
//   sheet    the new routine sheet, Who on top
//   page     a routine's page: Last runs name the agent of each run
//   role     the role sheet opened from the Who row
//   chat     the group chat: the routine's answer with its name under it, then an ordinary reply
// The model is filled in by hand: no host, no cloud. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot, type Entry } from '@shared/models'
import { StoreContext } from '../store/context'
import { BotStore } from '../store/bot-store'
import { groupRoutinesFor, type RoomRoutine } from '../store/group-routines-store'
import type { HostClient } from '../client/host-client'
import { DetailsPanel } from '../views/thread/DetailsPanel'
import { routineAsKith } from '../views/routines/group-routine'
import { RoleSheet } from '../views/routines/GroupWho'
import { RoutineEditorView } from '../views/routines/RoutineEditorView'
import '../views/thread/chat-controls.css'
import { ChatRow } from '../views/thread/ChatRows'
import '../views/thread/thread.css'

const scene = new URLSearchParams(location.search).get('scene') ?? 'info'

const agent = (id: string, name: string, description: string) => normalizeBot({ id, hqAgent: id, name, description, backend: 'claude', model: 'sonnet' })
const coder = agent('coder', 'coder', '')
const lab = agent('lab', 'lab', 'Reads papers, runs experiments')
const designer = agent('designer', 'designer', 'Screens, decks and critique')
const group = normalizeBot({ id: 'projsoc', kind: 'group', name: 'ProjSoc', description: '', members: ['coder', 'lab', 'designer'], labels: [] })

const draft = { kind: 'cron', amount: '1', unit: 3600, calendarStyle: 'custom', weekday: 5, selectedDays: [], monthDay: 1, minuteStep: 15, hour: 17, minute: 0, at: 0, expression: '0 17 * * 5', zone: 'Australia/Sydney', original: [] }
const host: Record<string, () => Promise<unknown>> = {
  routineSchedule: async () => ({ draft, triggers: [], summary: 'Fridays at 17:00', nextRunAt: Date.now() + 86_400_000 * 3 }),
}
const client = new Proxy({}, { get: (_t, name: string) => (name === 'then' ? undefined : name === 'call' ? (m: string) => (host[m] ?? (() => Promise.reject(new Error('demo'))))() : () => Promise.reject(new Error('demo'))) }) as unknown as HostClient

const store = new BotStore({ id: 'mac-1', name: 'Mac', signKey: '', urls: [] }, true, () => { throw new Error('demo') }, 'dev')
store.bots = new Map([coder, lab, designer, group].map((b) => [b.id, b]))
store.ready = async () => client

const day = 86_400_000
const reading: RoomRoutine = {
  id: 'reading-list', room: group.id, role: 'researcher', holder: scene === 'nobody' ? null : 'lab', name: 'Reading list',
  task: "Pick three readings for Monday's meeting. Say how long each takes and which to start with.",
  schedule: { cron: '0 17 * * 5', tz: 'Australia/Sydney' }, paused: false, nextAt: Date.now() + 3 * day,
  lastRun: scene === 'nobody' ? { state: 'skipped', at: Date.now() - 5 * day, detail: 'Nobody holds the role Researcher.' } : { state: 'done', at: Date.now() - 5 * day },
}
const agenda: RoomRoutine = {
  id: 'monday-agenda', room: group.id, role: 'lead', holder: 'coder', name: 'Monday agenda', task: 'Post the agenda.',
  schedule: { cron: '0 9 * * 1' }, paused: false, nextAt: Date.now() + 4 * day, lastRun: { state: 'done', at: Date.now() - 3 * day },
}
const model = groupRoutinesFor(store, group.id)
model.load = async () => {}
model.routinesAvailable = true
model.routines = [agenda, reading]
model.roles = [
  { id: 'lead', name: 'Lead', holder: 'coder', reserved: true },
  ...(scene === 'nobody' ? [] : [{ id: 'researcher', name: 'Researcher', holder: 'lab', reserved: false }]),
]
model.runs = async () => [
  { id: 'a', state: 'done', at: Date.now() - 5 * day, agent: 'lab' },
  { id: 'b', state: scene === 'nobody' ? 'skipped' : 'done', at: Date.now() - 12 * day, agent: scene === 'nobody' ? null : 'lab', detail: scene === 'nobody' ? 'No Researcher' : null },
  { id: 'c', state: 'done', at: Date.now() - 19 * day, agent: 'coder' },
]
const target = (routine: RoomRoutine | null) => ({
  model, room: group.id, roomName: group.name, agents: [coder, lab, designer], routine,
  agentName: (id: string) => store.bots.get(id)?.name ?? null,
  postsLine: 'Posts in ProjSoc, where the people in it see the result.',
})

const said = (id: string, text: string, data: Record<string, unknown> = {}): Entry => ({
  id, seq: 0, botId: group.id, threadId: null, rev: 1, kind: 'agent', turn: 1, createdAt: Date.now() - day, updatedAt: Date.now() - day,
  data: { text, final: true, author: 'lab', ...data },
})
const chat = [
  said('e1', 'Three readings for Monday, 50 minutes in all. Start with the short one on interviews; the other two build on it.', { routine: { id: 'reading-list', name: 'Reading list', run: 'r1' } }),
  said('e2', 'The second. It covers how to word the questions.'),
]

const body = scene === 'chat' ? (
  <div style={{ width: 520, padding: 20 }}>
    {chat.map((e, i) => <ChatRow key={e.id} entry={e} groupStart={i === 0} chat={group} />)}
  </div>
) : scene === 'sheet' || scene === 'page' ? (
  <div style={{ width: 540 }}>
    <RoutineEditorView botId="" routine={scene === 'page' ? routineAsKith(reading, 'lab') : null} saved={() => {}} group={target(scene === 'page' ? reading : null)} />
  </div>
) : scene === 'role' ? (
  <RoleSheet model={model} agents={[coder, lab, designer]} role="researcher" open onClose={() => {}} />
) : (
  <div style={{ width: 340, height: 1200, position: 'relative' }}>
    <DetailsPanel botId={group.id} routineId={null} callBlocked={null} onCall={() => {}} tab="details" setTab={() => {}} editGroup={() => {}} addMember={() => {}} addPerson={() => {}} close={() => {}} />
  </div>
)

createRoot(document.getElementById('root')!).render(<StoreContext.Provider value={store}>{body}</StoreContext.Provider>)
