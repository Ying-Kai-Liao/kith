import { useEffect, useState } from 'react'
import { fromOnePassword, keychainKeys, keychainLine, keyRows, onePasswordLine } from '@shared/keys-rows'
import { Button, CardSection, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { KeysStore } from '../../store/keys-store'
import { pluginsFor } from '../marketplace/plugins'
import { ServiceLogo } from '../marketplace/pieces'
import { KeychainPane } from './KeychainPane'
import { KeysDetail } from './KeysDetail'
import { OnePasswordPane } from './OnePasswordPane'
import { errorText } from './parts'
import './keys.css'

/** The password managers' rows; the others are `service:` and `connector:` ids. */
const KEYCHAIN = 'manager:keychain'
const ONE_PASSWORD = 'manager:onepassword'

// One store per computer, so reopening Settings shows the last answer while it reads again.
const stores = new WeakMap<BotStore, KeysStore>()

function useKeys(host: BotStore | null | undefined): KeysStore | null {
  let model: KeysStore | null = null
  if (host) {
    model = stores.get(host) ?? null
    if (!model) stores.set(host, (model = new KeysStore(() => host.ready())))
  }
  useModel(model)
  const online = host?.connection.kind === 'online'
  useEffect(() => void (online && model?.load()), [online, model])
  return model
}

/**
 * Settings → Keys and accounts (owner only): the keys agents use, one row per service or connector with who has it,
 * and the password managers. A row opens its detail in the right-hand pane. It never shows or fetches a value; adding
 * a key happens in a chat card.
 */
export function KeysView() {
  const app = useApp()
  const host = app.local
  const store = useKeys(host)
  const [selected, setSelected] = useState<string | null>(null)
  const [signing, setSigning] = useState<string | null>(null)
  const [signInError, setSignInError] = useState<string | null>(null)
  if (!host || !store) return <CardSection><Text tone="secondary">Not connected to a computer.</Text></CardSection>

  const bots = [...host.bots.values()].filter((b) => b.hqAgent && b.kind !== 'group')
  const display = (agent: string) => bots.find((b) => b.hqAgent === agent)?.name ?? agent
  const botFor = (agent: string) => bots.find((b) => b.hqAgent === agent)?.id ?? null
  const rows = keyRows(store.keys, store.connectors, store.available, display)

  const signIn = async (id: string) => {
    if (signing) return
    setSigning(id)
    setSignInError(null)
    try {
      await pluginsFor(host).signIn(id)
      await store.load()
    } catch (e) {
      setSignInError(errorText(e))
    }
    setSigning(null)
  }

  if (!store.loaded) {
    return <CardSection>{store.error ? <Text tone="secondary">{store.error}</Text> : <Spinner size={14} />}</CardSection>
  }
  const onePassword = onePasswordLine(store.onePassword, fromOnePassword(store.connectors))
  const keychainCount = store.error && store.keys.length === 0 && store.connectors.length === 0 ? null : keychainKeys(store.keys, store.connectors).length
  const current = rows.some((r) => r.id === selected) || selected === KEYCHAIN || selected === ONE_PASSWORD ? selected : null

  return (
    <div className="keys-split">
      <div className="keys-list">
        {store.error ? <CardSection><Text tone="secondary">Couldn't reach this computer: {store.error}{rows.length > 0 ? ' This list may be old.' : ''}</Text></CardSection> : null}
        {signInError ? <CardSection><Text tone="danger" role="alert">{signInError}</Text></CardSection> : null}
        <CardSection title="Services" footer="Keys live on this computer. Removing access stops an agent from using a key.">
          {rows.length === 0 ? <Text tone="secondary">No keys yet. When an agent needs a service's key, a card in your chat with it asks for the key.</Text> : null}
          {rows.map((row) => (
            <div key={row.id} className={`keys-row${current === row.id ? ' selected' : ''}`}>
              <button className="keys-row-open" onClick={() => setSelected(row.id)} aria-pressed={current === row.id}>
                <ServiceLogo site={row.site} name={row.title} registryName={row.registryName} size={32} />
                <span className="keys-row-text">
                  <Text tone="text" truncate>{row.title}</Text>
                  <Text size="caption" tone="secondary" truncate>{row.subtitle}</Text>
                </span>
                {row.signedOut ? null : <Icon name="chevron.right" size={10} />}
              </button>
              {row.signedOut ? (
                <Button disabled={signing !== null} onClick={() => void signIn(row.id.slice('connector:'.length))}>
                  {signing === row.id.slice('connector:'.length) ? <Spinner size={12} /> : 'Sign in'}
                </Button>
              ) : null}
            </div>
          ))}
        </CardSection>
        <CardSection title="Password managers" footer="Every key is kept in one of these. Agents use keys without seeing them.">
          {[
            { id: KEYCHAIN, icon: 'key', title: 'Keychain', subtitle: keychainLine(keychainCount) },
            { id: ONE_PASSWORD, icon: 'lock.shield', title: '1Password', subtitle: onePassword },
          ].map((m) => (
            <div key={m.id} className={`keys-row${current === m.id ? ' selected' : ''}`}>
              <button className="keys-row-open" onClick={() => setSelected(m.id)} aria-pressed={current === m.id}>
                <span className="keys-row-icon"><Icon name={m.icon} size={18} /></span>
                <span className="keys-row-text">
                  <Text tone="text">{m.title}</Text>
                  {m.subtitle ? <Text size="caption" tone="secondary" truncate>{m.subtitle}</Text> : null}
                </span>
                <Icon name="chevron.right" size={10} />
              </button>
            </div>
          ))}
        </CardSection>
      </div>
      <div className="keys-pane">
        {current === KEYCHAIN ? <KeychainPane store={store} onSelect={setSelected} />
          : current === ONE_PASSWORD ? <OnePasswordPane store={store} client={() => host.ready()} onSelect={setSelected} />
          : current ? <KeysDetail key={current} store={store} selected={current} display={display} botFor={botFor} />
          : <Text tone="secondary">Select a row to see more.</Text>}
      </div>
    </div>
  )
}
