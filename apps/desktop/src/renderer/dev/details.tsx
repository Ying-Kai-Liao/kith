// Dev-only gallery of the agent Details panel (`/details.html`; the Screens run shoots it in light and dark).
// One agent on the Details tab, inside the 340 px inspector width. No cloud, no host: the store never connects and
// a made-up host client answers the reads, as the kith CLI would (`?scene=` picks what it says).
//   (none)  an agent with connectors and skills, one of each state
//   empty   an agent with neither
//   error   kith read neither list (each says why)
//   many    eight connections and eight skills: six rows and See all
//   connecting / failed   a Composio row after Connect was tapped: waiting for the browser; the sign-in did not work
//   down    the host did not answer at all
// Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot } from '@shared/models'
import { parseKithInfoResult } from '@shared/kith-info'
import { parseAvailable, parseTools } from '@shared/kith-tools'
import { StoreContext } from '../store/context'
import { BotStore } from '../store/bot-store'
import type { HostClient } from '../client/host-client'
import { DetailsPanel } from '../views/thread/DetailsPanel'
// ThreadView imports this in the app; without it the close x has no ring.
import '../views/thread/chat-controls.css'

const scene = new URLSearchParams(location.search).get('scene') ?? 'full'

const bot = normalizeBot({ id: 'designer', hqAgent: 'designer', name: 'Designer', description: 'Layouts, colours and type', backend: 'claude', model: 'sonnet' })

const skillsOf = (names: [string, string][]) => names.map(([name, description]) => ({ name, description, source: 'package' }))
const info = (empty: boolean) => ({
  agent: 'designer', description: 'Layouts, colours and type', harness: 'claude', model: 'sonnet', permission_mode: 'auto',
  role: { intro: 'You design screens and brand work.', sections: [] },
  skills: empty ? [] : skillsOf([['critique', 'Review a screen against the board'], ['palette', 'Pick colours that pass contrast']]),
  tools: empty ? [] : ['figma-export'], mcp_servers: empty ? [] : [{ name: 'figma', kind: 'stdio', command: 'npx', url: null }], plugins: [],
  projects: [], schedules: [], errors: {},
})

const connectors = [
  { name: 'figma', description: 'Read frames and comments from Figma files', profile: 'figma/studio', declared: true, status: 'ok', missing: [] },
  { name: 'notion', description: 'Notion API (an internal integration)', profile: 'notion/library', declared: false, status: 'signed out', missing: [] },
  { name: 'linear', description: 'Linear issues and projects', profile: 'linear/work', declared: false, status: 'missing secrets', missing: ['API_KEY'] },
  { name: 'stripe', description: 'Stripe dashboard, read only', profile: 'stripe/old', declared: false, status: 'unknown service', missing: [] },
  // The scenes that tap Connect use a Composio app, whose sign-in the page can wait on or fail.
  scene === 'connecting' || scene === 'failed'
    ? { name: 'composio-slack', description: 'Chat', profile: null, declared: false, status: 'not granted', missing: [] }
    : { name: 'github', description: 'Repos and issues', profile: null, declared: false, status: 'not granted', missing: [] },
]
const more = Array.from({ length: 4 }, (_, i) => ({ name: `service-${i + 1}`, description: 'Connected', profile: `s/${i}`, declared: false, status: 'ok', missing: [] }))
const moreSkills = Array.from({ length: 6 }, (_, i) => ({ name: `skill-${i + 1}`, kind: 'linked', description: 'Added from GitHub' }))
const installed = [
  { id: 'linear', name: 'Linear', description: 'Linear issues', registryName: 'app.linear/mcp', kind: 'remote', keys: ['API_KEY'] },
  { id: 'composio-slack', name: 'Slack', description: 'Chat', kind: 'composio', keys: [] },
  { id: 'github', name: 'GitHub', description: 'Repos and issues', kind: 'remote', keys: [] },
]
const skills = [
  { name: 'critique', kind: 'own', description: 'Review a screen against the board' },
  { name: 'palette', kind: 'own', description: 'Pick colours that pass contrast' },
  { name: 'type-scale', kind: 'learned', description: 'The modular scale this agent settled on for Kith' },
  { name: 'frontend-design', kind: 'linked', description: 'Distinctive, production-grade frontend interfaces' },
]
const available = [
  { name: 'figma', display: 'Figma', auth: 'Personal access token', connected: ['designer'] },
  { name: 'github', display: 'GitHub', auth: 'Sign in', connected: ['coder'] },
  { name: 'slack', display: 'Slack', auth: 'Sign in', connected: [] },
]

const host: Record<string, (b?: unknown) => Promise<unknown>> = {
  kithInfo: async () => parseKithInfoResult({ info: info(scene === 'empty'), fetchedAt: Date.now() }),
  kithTools: async () => scene === 'down' ? Promise.reject(new Error('The host is not answering. Try again in a moment.')) : parseTools(scene === 'empty' ? { connectors: [], skills: [] }
    : scene === 'error' ? { connectors: [], skills: [], connectorsError: '`kith designer connectors --json` didn\'t print JSON', skillsError: 'kith timed out after 120 s' }
    : scene === 'many' ? { connectors: [...connectors, ...more], skills: [...skills, ...moreSkills] }
    : { connectors, skills }),
  connectors: async () => ({ items: installed }),
  composioStatus: async () => ({ configured: true }),
  composioConnect: async () => scene === 'failed' ? Promise.reject(new Error('Composio is not answering')) : { status: 'redirect', connection: 'c1', url: '' },
  composioConnection: async () => ({ status: 'initiated' }),
  kithConnectorsAvailable: async () => parseAvailable(available),
}
// `call` is what the market models go through (`market.connectors`, `market.composioStatus`).
const call = (method: string, args?: unknown) => (host[method] ?? (() => Promise.reject(new Error('demo'))))(args)
// A client that answers only what the page reads; any other call fails like a host that is not there.
const client = new Proxy({}, { get: (_t, name: string) => (name === 'then' ? undefined : name === 'call' ? call : host[name] ?? (() => Promise.reject(new Error('demo')))) }) as unknown as HostClient

// A real store that never connects, so every other read stays empty. A hand-made fake lacked fields the panel's
// children read (hello, members, ...), so React threw and the page painted nothing.
const store = new BotStore({ id: 'mac-1', name: 'Mac', signKey: '', urls: [] }, true, () => { throw new Error('demo') }, 'dev')
store.bots = new Map([[bot.id, bot]])
store.ready = async () => client

createRoot(document.getElementById('root')!).render(
  <StoreContext.Provider value={store}>
    <div style={{ width: 340, height: 1900, position: 'relative' }}>
      <DetailsPanel botId={bot.id} routineId={null} callBlocked={null} onCall={() => {}} tab="details" setTab={() => {}} editGroup={() => {}} addMember={() => {}} addPerson={() => {}} close={() => {}} />
    </div>
  </StoreContext.Provider>,
)
