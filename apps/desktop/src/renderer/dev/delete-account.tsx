// Dev-only gallery of Settings › Account's Delete account card (`/delete-account.html?s=<scene>`): the question for an owner
// with people, for someone with nothing, the wait, and each result. Static data, no main process. Taken by
// tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import { deleteWords, outcomeWords } from '@shared/delete-account'
import '../styles/theme.css'
import '../components/overlay.css'
import { DeleteAccountDialog, type DeletePhase } from '../views/settings/DeleteAccount'

const person = (name: string) => ({ userId: `user_${name}`, name })
const owner = deleteWords(
  { macs: ['Studio Mac'], sharers: [person('Rowan Pike')], people: [person('Ines Duarte'), person('Callum Bright')], bots: [] },
  { macs: [], shared: false },
  { people: [{ name: 'Callum Bright', chats: ['telegram'] }], all: true },
)
const phases: Record<string, DeletePhase> = {
  owner: { step: 'ask', words: owner },
  plain: { step: 'ask', words: deleteWords({ macs: [], sharers: [], people: [], bots: [] }, { macs: [], shared: false }, { people: [], all: true }) },
  busy: { step: 'busy' },
  failed: { step: 'failed', text: outcomeWords({ kind: 'failed', offline: true }, [], null) },
  unsure: { step: 'unsure', text: outcomeWords({ kind: 'unsure' }, [], null) },
  done: { step: 'done', text: outcomeWords({ kind: 'deleted', appleLeft: true }, ['Studio Mac'], 'ines@example.com') },
}
const scene = new URLSearchParams(location.search).get('s') ?? 'owner'

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)', minHeight: '100vh' }} data-shot={scene}>
    <DeleteAccountDialog phase={phases[scene] ?? phases.owner!} onDelete={() => {}} onClose={() => {}} />
  </div>,
)
