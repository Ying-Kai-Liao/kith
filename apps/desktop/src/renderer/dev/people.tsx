// Dev-only gallery of the people-share screens (`/people.html`; the Screens run shoots each `data-shot` on its own):
// My code, a pasted link's confirm and added states, "Share with <name>" and its removed refusal, the agent's Share with
// faces and Has rows, Someone new, the cards in a person chat, the person view and the Account pane's People section.
// Everything runs on fakes: no cloud, no host. Not part of the app build.
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../views/settings/settings.css'
import '../views/people/people.css'
import '../web/web.css'
import type { Contact } from '@shared/cloud-contract.gen'
import type { Person } from '@shared/people'
import type { ShareCard } from '@shared/people-share'
import { ModalHeader } from '../components/Overlay'
import { VStack } from '../components/Stack'
import { AddPeopleModel, type AddPeopleDeps } from '../store/add-people'
import type { BotStore } from '../store/bot-store'
import { peopleFor } from '../store/people-store'
import { ShareModel, type ShareDeps } from '../store/share-agents'
import { AddPeopleBody } from '../views/people/AddPeopleSheet'
import { PersonSheetBody } from '../views/people/PersonSheet'
import { PersonLimitPage } from '../views/people/PersonLimitPage'
import { SharePanel } from '../views/people/SharePanel'
import { FacesRow, HasRows, ShareToContact, SomeoneNewLink, facesFor } from '../views/ShareAgentSheet'
import { PeopleCard } from '../views/settings/AccountShareSlot'
import { ShareCardView } from '../web/PersonChatViews'
import { ShareOpener } from '../web/share-open'

const CODE = 'AbCdEfGhIjKlMnOpQrStUv'
const contact = (userId: string, name: string, over: Partial<Contact> = {}): Contact => ({ contactId: `ct_${userId}`, other: { userId, name }, role: 'inviter', epoch: 1, base: 1, live: true, ...over })
const person = (personId: string, name: string, agents: Record<string, 'guest' | 'member'>, userId: string): Person => ({
  personId, name, userId, agents, everyoneAgents: {}, createdAt: Date.UTC(2026, 10, 28), projects: [], joined: true, openInvites: 0, autoBots: false, revoked: false,
  devices: [{ key: personId, name: 'MacBook', platform: 'macos', lastSeenAt: Date.now() - 3_600_000, connected: false }],
})

const contacts = [contact('u-ben', 'Ben'), contact('u-ann', 'Ann'), contact('u-leo', 'Leo', { live: false, endedBy: 'me', mayUndo: true })]
const people = [{ ...person('ben', 'Ben', { designer: 'guest', coder: 'member' }, 'u-ben'), groupProjects: [{ project: 'kith', room: 'g1', roomName: 'Run club' }, { project: 'weekly-totals', room: 'g2', roomName: 'Design crit' }] }, person('ann', 'Ann', {}, 'u-ann')]

const bot = (id: string, name: string, description: string) => ({ id, hqAgent: id, name, description })
const store = {
  roster: [bot('designer', 'Designer', 'Layouts, colours and type'), bot('coder', 'Coder', 'Writes and fixes code'), bot('pacer', 'Pacer', 'Plans the week')],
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
model.limits = { ben: { budget: 20, spent: 4.12, month: 'December' } }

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
const refusing: ShareDeps = { ...shareDeps, shareAgent: async () => { throw { status: 400, message: 'You removed Leo. Undo to share again.' } } }

/** Open shows enabled in the gallery; nothing is pressed there. */
const galleryOpener = new ShareOpener({ isMember: () => true, startChat: async () => true, join: async () => ({ ok: true }), send: async () => true, now: Date.now })

const card = (over: Partial<ShareCard> = {}): ShareCard => ({
  card: 'sc_1', msgId: 'm1', at: 1, owner: 'u-kai', computerId: 'mac-1',
  agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: 'Layouts, colours and type', stopped: false }],
  inviteId: 'inv_1', token: 'tok', expiresAt: Date.now() + 86_400_000, openedAt: null, ...over,
})

const sheet = { width: 420, borderRadius: 16, background: 'var(--background)', boxShadow: '0 8px 30px rgba(0,0,0,.18)', overflow: 'hidden' } as const

function Frame({ title, children, id, width }: { title: string; children: ReactNode; id: string; width?: number }) {
  return (
    <div id={id} data-shot={id} style={{ marginBottom: 28, padding: 8, width: (width ?? 420) + 16 }}>
      <div className="kith-text-label" style={{ color: 'var(--kith-muted)', margin: '0 0 10px' }}>{title}</div>
      <div style={{ ...sheet, width: width ?? 420 }}>{children}</div>
    </div>
  )
}

/** A model driven to the state a scene shows, so the shot is deterministic. */
function useDriven<T>(make: () => T, drive: (m: T) => Promise<void>): T | null {
  const [m, setM] = useState<T | null>(null)
  useEffect(() => {
    const made = make()
    void drive(made).then(() => setM(made))
  }, []) // eslint-disable-line react-hooks/exhaustive-deps
  return m
}

function Gallery() {
  const faces = useMemo(() => facesFor(contacts, people, 'designer'), [])
  const ask = useMemo(() => new ShareModel(shareDeps, 'u-ann', ['designer']), [])
  const added = useDriven(() => new AddPeopleModel(addDeps()), async (m) => { await m.paste(`https://kithbot.app/p/${CODE.replace('A', 'B')}`); await m.confirm() })
  const confirm = useDriven(() => new AddPeopleModel(addDeps()), (m) => m.paste(`https://kithbot.app/p/${CODE.replace('A', 'B')}`))
  const removed = useDriven(() => new ShareModel(refusing, 'u-leo', ['designer']), (m) => m.share())
  const owner = card({ openedAt: Date.now() - 1_200_000 })
  const holders = [{ person: people[0]!, role: 'guest' as const }]
  return (
    <div style={{ background: 'var(--kith-ground)', color: 'var(--kith-ink)', padding: '24px var(--kith-gutter) 1px', display: 'flex', flexWrap: 'wrap', gap: '0 32px', alignItems: 'flex-start' }}>
      <div>
        <Frame id="my-code" title="Add people · My code"><AddPeopleBody store={null} deps={addDeps()} onDone={() => {}} /></Frame>
        {confirm ? <Frame id="paste-confirm" title="Add people · Paste a link, confirm"><AddPeopleBody store={null} model={confirm} onDone={() => {}} /></Frame> : null}
        {added ? <Frame id="paste-added" title="Add people · After the add"><AddPeopleBody store={store} model={added} onDone={() => {}} /></Frame> : null}
      </div>
      <div>
        <Frame id="share-popover" title="Share with Ben"><SharePanel store={store} userId="u-ben" name="Ben" email="ben@example.com" preset={['designer']} firstShare deps={shareDeps} onDone={() => {}} /></Frame>
        {removed ? <Frame id="share-removed" title="Share with Leo · removed"><SharePanel store={store} userId="u-leo" name="Leo" preset={['designer']} firstShare={false} model={removed} onDone={() => {}} /></Frame> : null}
        <Frame id="share-agent" title="Share Designer">
          <ModalHeader title="Share Designer" />
          <VStack gap={14} className="people-body">
            <FacesRow faces={faces} pick="ct_u-ann" onPick={() => {}} />
            <ShareToContact share={ask} name="Ann" />
          </VStack>
        </Frame>
        <Frame id="has-rows" title="Share Designer · Has Designer">
          <ModalHeader title="Share Designer" />
          <VStack gap={2} className="people-body">
            <HasRows holders={holders} pending={[{ key: 'inv', name: 'Cy', role: 'guest', onOpen: () => {} }]} onHolder={() => {}} />
          </VStack>
        </Frame>
        <Frame id="someone-new" title="Share Designer · Someone new">
          <ModalHeader title="Share Designer" subtitle="Link ready" />
          <SomeoneNewLink agent="Designer" invite={{ inviteId: 'inv', link: 'https://kithbot.app/i/mac-1/inv_1#t=abcdefghijkl', expiresAt: Date.now() + 7 * 86_400_000, personId: 'guest-1a2b3c' }} onDone={() => {}} />
        </Frame>
      </div>
      <div>
        <Frame id="person-view" title="Person view"><PersonSheetBody store={store} opened={people[0]!} userId="u-ben" email="ben@example.com" onDone={() => {}} /></Frame>
        <Frame id="person-limit" title="Person view · Monthly limit"><PersonLimitPage store={store} personId="ben" name="Ben" cap={model.limits.ben!} onBack={() => {}} /></Frame>
        <Frame id="account-people" title="Account pane · People" width={520}>
          <div style={{ padding: 16 }}>
            <PeopleCard
              rows={[
                { key: 'ben', name: 'Ben', userId: 'u-ben', line: 'Has Designer, Coder' },
                { key: 'ann', name: 'Ann', userId: 'u-ann', line: 'Chat kept, nothing shared' },
              ]}
              onAdd={() => {}}
            />
          </div>
        </Frame>
        <div id="cards" data-shot="cards" style={{ ...sheet, padding: 16, display: 'flex', flexDirection: 'column', gap: 6 }}>
          <ShareCardView card={owner} mine name="Ben" opener={null} now={Date.now()} />
          <ShareCardView card={card()} mine={false} name="Kai" opener={galleryOpener} now={Date.now()} />
          <ShareCardView card={card({ agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: null, stopped: true }] })} mine={false} name="Kai" opener={null} now={Date.now()} />
        </div>
      </div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<Gallery />)
