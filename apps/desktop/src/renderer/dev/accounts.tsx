// Dev-only gallery of the guest's own accounts (`/accounts.html?s=<scene>`): the web page "Shared with you" with each account
// state, its connect dialog, the account page, and Kai's side (the share sheet's switch and the per-share page).
// One scene per load so each is shot on its own; `window.__model` and `window.__host` let a shot step the sign-in.
// Everything runs on fakes: no cloud, no host. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../views/settings/settings.css'
import '../views/people/people.css'
import '../web/web.css'
import type { GuestShare, MyAccounts } from '@shared/host-contract.gen'
import type { Person } from '@shared/people'
import { ModalHeader } from '../components/Overlay'
import { VStack } from '../components/Stack'
import type { BotStore } from '../store/bot-store'
import { GuestAccountsModel } from '../store/guest-accounts'
import { peopleFor } from '../store/people-store'
import { ShareModel, type ShareDeps } from '../store/share-agents'
import { OwnAccountsModel } from '../web/own-accounts'
import { SharedWithYouPage, SharedWithYouRow } from '../web/SharedWithYou'
import { ShareAgentPage } from '../views/people/OwnAccounts'
import { ShareToContact } from '../views/ShareAgentSheet'

const DRIVE = 'composio-googledrive'
const scene = new URLSearchParams(location.search).get('s') ?? 'connected'

const granted = [
  { agent: 'designer', name: 'designer', role: 'guest' as const },
  { agent: 'coder', name: 'coder', role: 'member' as const },
]
const guestStore = { granted, hostName: 'Studio Mac', ready: async () => ({}) } as unknown as BotStore

const agentsOn = (...on: string[]): MyAccounts['agents'] => granted.map((g) => ({ agent: g.agent, allowed: on.includes(g.agent) }))
const account = (state: MyAccounts['accounts'][number]['state'], usedBy: string[] = []): MyAccounts['accounts'][number] => ({ connector: DRIVE, name: 'Google Drive', state, email: state === 'connecting' ? null : 'ben.l@example.com', usedBy })

const data: Record<string, MyAccounts> = {
  hidden: { accounts: [], agents: [] },
  notconnected: { accounts: [], agents: agentsOn('designer', 'coder') },
  connecting: { accounts: [account('connecting')], agents: agentsOn('designer', 'coder') },
  connected: { accounts: [account('connected', ['designer'])], agents: agentsOn('designer', 'coder') },
  mixed: { accounts: [account('connected', ['designer'])], agents: agentsOn('designer') },
  signedout: { accounts: [account('signedOut', ['designer'])], agents: agentsOn('designer', 'coder') },
  off: { accounts: [account('connected')], agents: agentsOn() },
  failed: { accounts: [account('failed')], agents: agentsOn('designer', 'coder') },
}

/** A host the shot steps: `window.__host.next` is what myAccounts answers next; `block` makes the new tab fail. */
const host = { current: data.notconnected!, block: false, opened: [] as string[] }
Object.assign(window, { __host: host })

function guest(key: string, view: 'page' | 'account' | 'connect' | 'wide') {
  host.current = structuredClone(data[key] ?? data.connected!)
  const model = new OwnAccountsModel({
    myAccounts: async () => structuredClone(host.current),
    connect: async () => ({ url: 'https://accounts.example/signin' }),
    use: async () => ({ ok: true }),
    disconnect: async () => ({ ok: true }),
    open: (url) => (host.opened.push(url), !host.block),
  })
  model.data = structuredClone(host.current)
  model.loaded = true
  Object.assign(window, { __model: model })
  const page = (
      <SharedWithYouPage computerId="mac-1" ownerName="Kai" store={guestStore} model={model} onBack={() => {}} onAskOwner={() => false} />
  )
  if (view === 'wide') {
    // The web window at desktop width: the chat list beside the page.
    return (
      <div className="web-shell" style={{ width: 1240, height: 760, background: 'var(--background)', border: '1px solid var(--kith-line, rgba(128,128,128,.25))' }}>
        <div className="web-main" data-view="list">
          <nav className="web-list">
            <section className="web-computer">
              <div className="web-computer-head"><span className="web-computer-name">Kai</span></div>
              <SharedWithYouRow selected onOpen={() => {}} />
              <button className="web-chat">designer</button>
              <button className="web-chat">coder</button>
            </section>
          </nav>
          <section className="web-thread">{page}</section>
        </div>
      </div>
    )
  }
  return <div style={{ width: 460, height: 900, background: 'var(--background)' }} className="web-shell">{page}</div>
}

// ---- Kai's side ----
const ben: Person = {
  personId: 'ben', name: 'Ben', userId: 'u-ben', agents: { designer: 'member' }, everyoneAgents: {}, createdAt: Date.UTC(2026, 11, 6), projects: [], joined: true, openInvites: 0, autoBots: false, revoked: false, devices: [],
}
const bot = (id: string, name: string) => ({ id, hqAgent: id, name, description: '' })
const ownerStore = {
  roster: [bot('designer', 'designer'), bot('coder', 'coder')], bots: new Map(), connection: { kind: 'online' }, isOwner: true, hostName: 'Studio Mac',
  computer: { id: 'mac-1' }, projects: async () => ({ projects: [] }), ready: async () => ({}),
} as unknown as BotStore
const people = peopleFor(ownerStore)
people.people = [ben]
people.supported = true

const shareDeps: ShareDeps = { shareAgent: async () => ({ personId: 'ben', card: 'sc', sent: true }), unrevokePerson: async () => ({}), contacts: async () => [], undoEnd: async () => ({}), setGuestAccounts: async () => ({}) }

function owner(key: string) {
  const frame = { width: 420, borderRadius: 16, background: 'var(--background)', overflow: 'hidden', border: '1px solid var(--kith-line, rgba(128,128,128,.25))' } as const
  if (key === 'own-switch-off' || key === 'own-switch-on') {
    const share = new ShareModel(shareDeps, 'u-ben', ['designer'])
    share.setOwnAccounts(key === 'own-switch-on')
    return (
      <div style={frame}>
        <ModalHeader title="Share designer" />
        <VStack gap={14} className="people-body"><ShareToContact share={share} name="Ben" accounts={{ agent: 'designer', computer: 'Studio Mac' }} /></VStack>
      </div>
    )
  }
  const shares: GuestShare[] = [{ agent: 'designer', person: 'ben', ownAccounts: key !== 'own-page-off', services: key === 'own-page-on' || key === 'own-page-unused' ? [] : key === 'own-page-off' ? [] : [DRIVE] }]
  if (key === 'own-page-on') shares[0]!.services = [DRIVE]
  const accounts = new GuestAccountsModel({ guestAccounts: async () => ({ shares }), setGuestAccounts: async () => ({ person: 'ben', ownAccounts: false, dropped: 0 }) })
  accounts.shares = shares
  accounts.supported = true
  return <div style={frame}><ShareAgentPage store={ownerStore} personId="ben" agent="designer" agentName="designer" accounts={accounts} onBack={() => {}} /></div>
}

const body = scene.startsWith('own-') ? owner(scene) : scene === 'wide' ? guest('connected', 'wide') : guest(scene.replace(/^(account|connect)-/, ''), scene.startsWith('account-') ? 'account' : scene.startsWith('connect-') ? 'connect' : 'page')
createRoot(document.getElementById('root')!).render(<div style={{ background: 'var(--kith-ground, var(--background))', color: 'var(--text)', padding: 24, display: 'flex', justifyContent: 'center' }} data-shot={scene}>{body}</div>)
