// Dev-only gallery of Settings › Keys' Password managers section and its two panes, from static demo data (no host).
// Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { keychainKeys, onePasswordLine, fromOnePassword, type ConnectorInfo } from '@shared/keys-rows'
import type { KeyRow } from '@shared/secret-card'
import { KeysStore } from '../store/keys-store'
import { KeychainPane } from '../views/settings/KeychainPane'
import { OnePasswordPane } from '../views/settings/OnePasswordPane'
import { KEYCHAIN, ONE_PASSWORD, PasswordManagers } from '../views/settings/PasswordManagers'
import '../views/settings/keys.css'
import '../views/marketplace/credentials.css'

const key = (service: string, account: string): KeyRow => ({ profile: `${service}/${account}`, service, account, owner: null, vars: [], agents: [], lastUsed: null })
const connectors: ConnectorInfo[] = [
  { id: 'notion-2', name: 'Notion', kind: 'remote', keys: [], auth: 'signedIn' },
  { id: 'linear', name: 'Linear', kind: 'local', keys: ['API_KEY'], keyStatus: [{ name: 'API_KEY', set: true, op: false }] },
  { id: 'notion', name: 'Notion', kind: 'local', keys: ['TOKEN'], keyStatus: [{ name: 'TOKEN', set: true, op: true }] },
  { id: 'stripe', name: 'Stripe', kind: 'local', keys: ['SECRET'], keyStatus: [{ name: 'SECRET', set: true, op: true }] },
]

function demo(keys: KeyRow[], cs: ConnectorInfo[], onePassword: boolean): KeysStore {
  const store = new KeysStore(() => Promise.reject(new Error('demo')))
  Object.assign(store, { keys, connectors: cs, onePassword, loaded: true })
  return store
}

function Scene({ store, selected }: { store: KeysStore; selected: string }) {
  const count = keychainKeys(store.keys, store.connectors).length
  const line = onePasswordLine(store.onePassword, fromOnePassword(store.connectors))
  const noop = () => {}
  return (
    <div className="keys-split" style={{ margin: '0 24px 40px' }}>
      <div className="keys-list">
        <PasswordManagers keychainCount={count} onePassword={line} current={selected} onSelect={noop} />
      </div>
      <div className="keys-pane">
        {selected === KEYCHAIN ? <KeychainPane store={store} onSelect={noop} /> : <OnePasswordPane store={store} client={() => Promise.reject(new Error('demo'))} onSelect={noop} />}
      </div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ paddingTop: 24 }}>
    <Scene store={demo([key('github', 'work'), key('github', 'home'), key('openai', 'default')], connectors, true)} selected={KEYCHAIN} />
    <Scene store={demo([], [], false)} selected={KEYCHAIN} />
    <Scene store={demo([key('github', 'work')], connectors, true)} selected={ONE_PASSWORD} />
    <Scene store={demo([key('github', 'work')], [connectors[0]], false)} selected={ONE_PASSWORD} />
  </div>,
)
