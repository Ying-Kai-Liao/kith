// Dev-only gallery of the agent Details panel (`/details.html`; the Screens run shoots it in light and dark).
// One plain agent on the Details tab, inside the 340 px inspector width. Everything runs on fakes: no cloud, no host.
// Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { Bot } from '@shared/models'
import { StoreContext } from '../store/context'
import type { BotStore } from '../store/bot-store'
import { DetailsPanel } from '../views/thread/DetailsPanel'

const bot = { id: 'designer', hqAgent: 'designer', name: 'Designer', description: 'Layouts, colours and type', backend: 'claude', model: 'sonnet', working: false } as unknown as Bot
const store = {
  bots: new Map([[bot.id, bot]]),
  myRooms: new Set<string>(),
  roster: [bot],
  connection: { kind: 'online' },
  isOwner: true,
  computer: { id: 'mac-1' },
  projects: async () => ({ projects: [] }),
  ready: async () => ({}),
} as unknown as BotStore

createRoot(document.getElementById('root')!).render(
  <StoreContext.Provider value={store}>
    <div style={{ width: 340, height: 720, position: 'relative' }}>
      <DetailsPanel botId={bot.id} routineId={null} callBlocked={null} onCall={() => {}} tab="details" setTab={() => {}} editGroup={() => {}} addMember={() => {}} addPerson={() => {}} close={() => {}} />
    </div>
  </StoreContext.Provider>,
)
