// Dev-only gallery of Settings › Shared with you: the list of sharers, a sharer's page, and its Try again alert, from static demo data (no host).
// Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { MyUsage } from '@shared/host-contract.gen'
import { OwnAccountsModel } from '../web/own-accounts'
import { SharerList, SharerPage, type Sharer } from '../views/settings/SharedWithYou'
import '../views/settings/shared-with-you.css'

const sharer: Sharer = {
  owner: 'Kai',
  computers: [
    { computerId: 'c1', name: 'Studio Mac', online: true, membershipId: 'm1', reported: true, agents: [
      { key: 'coder', name: 'Coder', level: 'Can work' },
      { key: 'designer', name: 'Designer', level: 'Can ask' },
    ] },
  ],
}
const other: Sharer = { owner: 'Mei', computers: [{ computerId: 'c2', name: 'MacBook', online: false, membershipId: 'm2', reported: true, agents: [{ key: 'house', name: 'House', level: 'Can ask' }] }] }
const usage: MyUsage = { agents: [{ agent: 'coder', name: 'Coder', spentCents: 1240, limitCents: 5000 }, { agent: 'designer', name: 'Designer', spentCents: 300, limitCents: 2000 }] }

const reject = () => Promise.reject(new Error('demo'))
const accounts = new OwnAccountsModel({ myAccounts: reject, connect: reject, use: reject, disconnect: reject, open: () => true })
Object.assign(accounts, {
  loaded: true,
  data: { accounts: [{ connector: 'github', name: 'GitHub', state: 'connected', email: 'me@example.com', usedBy: ['coder'] }], agents: [{ agent: 'coder', allowed: true }] },
})

const noop = () => {}
const frame = { margin: '0 24px 40px', maxWidth: 640 } as const

createRoot(document.getElementById('root')!).render(
  <div style={{ paddingTop: 24 }}>
    <div style={frame}><SharerList sharers={[sharer, other]} onOpen={noop} /></div>
    <div style={frame}><SharerPage sharer={sharer} usage={usage} accounts={accounts} leaving={false} failure={null} onBack={noop} onLeave={noop} onRetry={noop} /></div>
    <div style={frame}>
      <SharerPage sharer={sharer} usage={usage} accounts={accounts} leaving={false} failure={{ title: 'Left Studio Mac, could not leave MacBook', detail: 'Check the connection and try again.', canRetry: true }} onBack={noop} onLeave={noop} onRetry={noop} />
    </div>
  </div>,
)
