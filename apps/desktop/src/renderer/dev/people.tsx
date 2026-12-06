// Dev-only gallery of the people-share screens (`/people.html`; the Screens run shoots it): My code, a pasted link's
// confirm card, "Share with <name>", the agent's Share with faces, the cards in a person chat (owner and receiver) and
// the person view. Everything runs on fakes: no cloud, no host. Not part of the app build.
import { useMemo, type ReactNode } from 'react'
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../views/settings/settings.css'
import '../views/people/people.css'
import '../web/web.css'
import type { Contact } from '@shared/cloud-contract.gen'
import type { Person } from '@shared/people'
import type { ShareCard } from '@shared/people-share'
import { SegmentedChoice } from '../components/Controls'
import { ModalHeader } from '../components/Overlay'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import type { AddPeopleDeps } from '../store/add-people'
import type { BotStore } from '../store/bot-store'
import { peopleFor } from '../store/people-store'
import { ShareModel, type ShareDeps } from '../store/share-agents'
import { AddPeopleBody } from '../views/people/AddPeopleSheet'
import { PersonSheetBody } from '../views/people/PersonSheet'
import { SharePanel } from '../views/people/SharePanel'
import { FacesRow, ShareToContact, facesFor } from '../views/ShareAgentSheet'
import { ShareCardView } from '../web/PersonChatViews'

const CODE = 'AbCdEfGhIjKlMnOpQrStUv'
const contact = (userId: string, name: string, over: Partial<Contact> = {}): Contact => ({ contactId: `ct_${userId}`, other: { userId, name }, role: 'inviter', epoch: 1, base: 1, live: true, ...over })
const person = (personId: string, name: string, agents: Record<string, 'guest' | 'member'>, userId: string): Person => ({
  personId, name, userId, agents, everyoneAgents: {}, createdAt: 1, projects: [], joined: true, openInvites: 0, autoBots: false, revoked: false,
  devices: [{ key: personId, name: 'MacBook', platform: 'macos', lastSeenAt: Date.now() - 3_600_000, connected: false }],
})

const contacts = [contact('u-ben', 'Ben'), contact('u-ann', 'Ann'), contact('u-leo', 'Leo', { live: false, endedBy: 'me', mayUndo: true })]
const people = [person('ben', 'Ben', { designer: 'guest' }, 'u-ben'), person('ann', 'Ann', {}, 'u-ann')]

const bot = (id: string, name: string) => ({ id, hqAgent: id, name })
const store = {
  roster: [bot('designer', 'Designer'), bot('coder', 'Coder'), bot('pacer', 'Pacer')],
  bots: new Map(),
  connection: { kind: 'online' },
  isOwner: true,
  computer: { id: 'mac-1' },
  projects: async () => ({ projects: [] }),
  ready: async () => ({}),
} as unknown as BotStore
const model = peopleFor(store)
model.people = people
model.supported = true

const addDeps = (over: Partial<AddPeopleDeps> = {}): AddPeopleDeps => ({
  myCode: async () => ({ code: CODE, link: `https://kithbot.app/p/${CODE}` }),
  resetMyCode: async () => ({ code: CODE, link: `https://kithbot.app/p/${CODE}` }),
  lookupCode: async () => ({ userId: 'u-mia', name: 'Mia' }),
  addContact: async () => contact('u-mia', 'Mia'),
  contacts: async () => [],
  myUserId: () => 'u-me',
  signedIn: () => true,
  ...over,
})
const shareDeps: ShareDeps = {
  shareAgent: async () => ({ personId: 'ben', card: 'sc_1', sent: true }),
  unrevokePerson: async () => ({}),
  contacts: async () => contacts,
  undoEnd: async () => ({}),
}

const card = (over: Partial<ShareCard> = {}): ShareCard => ({
  card: 'sc_1', msgId: 'm1', at: 1, owner: 'u-kai', computerId: 'mac-1',
  agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: 'Layouts, colours and type', stopped: false }],
  inviteId: 'inv_1', token: 'tok', expiresAt: Date.now() + 86_400_000, openedAt: null, ...over,
})

const sheet = { width: 420, borderRadius: 16, background: 'var(--background)', boxShadow: '0 8px 30px rgba(0,0,0,.18)', overflow: 'hidden' } as const

function Frame({ title, children, id }: { title: string; children: ReactNode; id: string }) {
  return (
    <div id={id} style={{ marginBottom: 28 }}>
      <div className="kith-text-label" style={{ color: 'var(--kith-muted)', margin: '0 0 10px' }}>{title}</div>
      <div style={sheet}>{children}</div>
    </div>
  )
}

function Gallery() {
  const faces = useMemo(() => facesFor(contacts, people, 'designer'), [])
  const ask = useMemo(() => new ShareModel(shareDeps, 'u-ben', ['designer']), [])
  const owner = card({ agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: null, stopped: false }], openedAt: Date.now() - 1_200_000 })
  return (
    <div style={{ background: 'var(--kith-ground)', color: 'var(--kith-ink)', padding: '24px var(--kith-gutter) 1px', display: 'flex', flexWrap: 'wrap', gap: '0 40px', alignItems: 'flex-start' }}>
      <div>
        <Frame id="my-code" title="Add people · My code"><AddPeopleBody store={null} deps={addDeps()} onDone={() => {}} /></Frame>
        <Frame id="paste-confirm" title="Add people · Paste a link, confirm"><AddPeopleBody store={null} deps={addDeps()} initialTab="paste" pasted={`https://kithbot.app/p/${CODE.replace('A', 'B')}`} onDone={() => {}} /></Frame>
      </div>
      <div>
        <Frame id="share-popover" title="Share with Ben"><SharePanel store={store} userId="u-ben" name="Ben" email="ben@example.com" preset={['designer']} firstShare deps={shareDeps} onDone={() => {}} /></Frame>
        <Frame id="share-agent" title="Share Designer">
          <ModalHeader title="Share Designer" />
          <VStack gap={14} className="settings-invite-body">
            <FacesRow faces={faces} pick="ct_u-ann" onPick={() => {}} />
            {faces.find((f) => f.key === 'ct_u-ann') ? <ShareToContact share={ask} name="Ann" /> : null}
          </VStack>
        </Frame>
      </div>
      <div>
        <Frame id="person-view" title="Person view"><PersonSheetBody store={store} opened={people[0]!} userId="u-ben" onDone={() => {}} /></Frame>
        <div id="cards" style={{ ...sheet, padding: 16, display: 'flex', flexDirection: 'column', gap: 6 }}>
          <Text size="caption" tone="secondary">In the person chat · the owner's side, then the receiver's</Text>
          <ShareCardView card={owner} mine name="Ben" opener={null} now={Date.now()} />
          <ShareCardView card={card()} mine={false} name="Kai" opener={null} now={Date.now()} />
          <ShareCardView card={card({ agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: null, stopped: true }] })} mine={false} name="Kai" opener={null} now={Date.now()} />
          <SegmentedChoice selection="ask" options={[{ id: 'ask', label: 'Can ask' }, { id: 'work', label: 'Can work' }]} onChange={() => {}} />
        </div>
      </div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<Gallery />)
