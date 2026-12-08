// Dev-only gallery of the agent Details panel (`/details.html`; the Screens run shoots it in light and dark).
// One plain agent on the Details tab, inside the 340 px inspector width. No cloud, no host.
// Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot } from '@shared/models'
import { StoreContext } from '../store/context'
import { BotStore } from '../store/bot-store'
import { DetailsPanel } from '../views/thread/DetailsPanel'
// ThreadView imports this in the app; without it the close x has no ring.
import '../views/thread/chat-controls.css'

const bot = normalizeBot({ id: 'designer', hqAgent: 'designer', name: 'Designer', description: 'Layouts, colours and type', backend: 'claude', model: 'sonnet' })
// A real store that never connects: `ready()` waits, then fails, so every host read stays empty. A hand-made fake
// lacked fields the panel's children read (hello, members, ...), so React threw and the page painted nothing.
const store = new BotStore({ id: 'mac-1', name: 'Mac', signKey: '', urls: [] }, true, () => { throw new Error('demo') }, 'dev')
store.bots = new Map([[bot.id, bot]])

createRoot(document.getElementById('root')!).render(
  <StoreContext.Provider value={store}>
    <div style={{ width: 340, height: 720, position: 'relative' }}>
      <DetailsPanel botId={bot.id} routineId={null} callBlocked={null} onCall={() => {}} tab="details" setTab={() => {}} editGroup={() => {}} addMember={() => {}} addPerson={() => {}} close={() => {}} />
    </div>
  </StoreContext.Provider>,
)
