// Dev-only gallery of the Edit group sheet (`/group-editor.html`; the Screens run shoots it in light and dark).
// The owner editing a room with a joined person (Ben), an invite waiting (Ann) and one that ran out (Leo).
// Offline store with the room's people filled in by hand: no host, no cloud. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot } from '@shared/models'
import type { Person } from '@shared/people'
import { StoreContext } from '../store/context'
import { BotStore } from '../store/bot-store'
import { peopleFor } from '../store/people-store'
import { roomPeopleFor } from '../store/room-people-store'
import { GroupEditorView } from '../views/bots/GroupEditorView'
// ThreadView imports this in the app; without it the sheet header's buttons have no ring.
import '../views/thread/chat-controls.css'

const person = (personId: string, name: string, connected: boolean): Person => ({
  personId, name, userId: `u-${personId}`, agents: { designer: 'guest', coder: 'guest' }, everyoneAgents: {}, createdAt: Date.UTC(2026, 10, 28), projects: [],
  joined: true, openInvites: 0, autoBots: false, revoked: false, devices: [{ key: personId, name: 'MacBook', platform: 'macos', lastSeenAt: Date.now() - 3_600_000, connected }],
})
const agent = (id: string, name: string, description: string) => normalizeBot({ id, hqAgent: id, name, description, backend: 'claude', model: 'sonnet' })
const designer = agent('designer', 'Designer', 'Layouts, colours and type')
const coder = agent('coder', 'Coder', 'Writes and fixes code')
const pacer = agent('pacer', 'Pacer', 'Plans the week')
const group = normalizeBot({ id: 'launch', kind: 'group', name: 'Launch', description: 'Ship the December release', members: ['designer', 'coder'], labels: ['launch'] })

// Never connects, so the room views read what is set below and nothing else.
const store = new BotStore({ id: 'mac-1', name: 'Mac', signKey: '', urls: [] }, true, () => { throw new Error('demo') }, 'dev')
store.bots = new Map([designer, coder, pacer, group].map((b) => [b.id, b]))

const room = roomPeopleFor(store, group.id)
room.enabled = true
room.stays = [{ person: 'ben', joinedGen: 1, leftGen: null }]
const people = peopleFor(store)
people.supported = true
people.people = [person('ben', 'Ben', true), person('ann', 'Ann', false), person('leo', 'Leo', false)]
const invite = (inviteId: string, personId: string, expiresAt: number) => ({ inviteId, personId, agents: {}, createdAt: Date.now(), expiresAt, usedAt: null, revokedAt: null, rooms: [{ room: group.id, done: false }] })
people.invites = [invite('i1', 'ann', Date.now() + 86_400_000), invite('i2', 'leo', Date.now() - 86_400_000)]

createRoot(document.getElementById('root')!).render(
  <StoreContext.Provider value={store}>
    <div style={{ width: 420, height: 900, position: 'relative' }}>
      <GroupEditorView group={group} />
    </div>
  </StoreContext.Provider>,
)
