// Dev-only gallery of the agent Access tab's "Give it a key" sheet (`/give-key.html`): saved keys grouped by service, none
// left to give, a failed grant, and the Add a new key form. Static data, no host. Taken by tools/screens.mjs for the
// Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { KeyRow } from '@shared/secret-card'
import { GiveKeyBody } from '../views/bots/kith/GiveKeySheet'

const key = (service: string, account: string, lastUsed: string | null = null): KeyRow => ({ profile: `${service}/${account}`, service, account, owner: null, vars: [], agents: [], lastUsed })
const noop = () => {}

/** The sheet's card, drawn where the modal would put it. .modal-content is transparent until a shown .modal-card is above it, so show it outright. */
function Card({ giveable, adding = false, error = null }: { giveable: KeyRow[]; adding?: boolean; error?: string | null }) {
  return (
    <div className="modal-content" style={{ position: 'relative', width: 460, height: 520, margin: '0 0 24px 24px', display: 'flex', flexDirection: 'column', opacity: 1, transform: 'none' }}>
      <GiveKeyBody agent="coder" giveable={giveable} adding={adding} busy={null} error={error} disabled={false} onGive={noop} onAdd={noop} onOpenCard={noop} onBack={noop} />
    </div>
  )
}

const keys = [key('github', 'work', '2026-12-17T10:00:00Z'), key('github', 'home'), key('openai', 'default', '2026-12-10T10:00:00Z')]

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)', padding: '24px 0', display: 'flex', flexWrap: 'wrap' }}>
    <Card giveable={keys} />
    <Card giveable={[]} />
    <Card giveable={keys} error="That key is gone." />
    <Card giveable={keys} adding />
  </div>,
)
