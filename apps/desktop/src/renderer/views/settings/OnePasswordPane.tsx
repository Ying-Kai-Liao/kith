import { onePasswordKeys } from '@shared/keys-rows'
import { CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import type { HostClient } from '../../client/host-client'
import type { KeysStore } from '../../store/keys-store'
import { OnePasswordForm } from '../marketplace/OnePasswordForm'
import { ManagerHeader } from './KeychainPane'

/** The 1Password pane: connect or disconnect with a service account token, and the keys that come from it. */
export function OnePasswordPane({ store, client, onSelect }: {
  store: KeysStore
  client: () => Promise<HostClient>
  onSelect: (id: string) => void
}) {
  const connected = store.onePassword
  const fromIt = onePasswordKeys(store.connectors)
  return (
    <>
      <ManagerHeader icon="lock.shield" title="1Password" detail={connected === null ? '' : connected ? 'Connected' : 'Not connected'} />
      <Text tone="secondary" className="keys-intro">Use op://vault/item/field in a connector's key. Kith reads the value when the connector runs.</Text>
      {connected ? (
        <CardSection title={`From 1Password · ${fromIt.length}`}>
          {fromIt.length === 0 ? <Text tone="secondary">No keys come from it yet.</Text> : null}
          {fromIt.map((k, i) => (
            <button key={`${k.id}:${k.key}:${i}`} className="keys-row-open" onClick={() => onSelect(k.id)}>
              <span className="keys-row-text">
                <Text tone="text" truncate>{k.connector}</Text>
                <Text size="caption" tone="secondary" truncate>{k.key}</Text>
              </span>
              <Icon name="chevron.right" size={10} />
            </button>
          ))}
        </CardSection>
      ) : null}
      {connected === null ? <Text tone="secondary">Couldn't read whether 1Password is connected.</Text> : (
        <CardSection footer="Use a service account with read access only to a dedicated shared vault. The 1Password CLI must be installed on the computer.">
          <OnePasswordForm client={client} connected={connected} onSaved={() => void store.load()} />
        </CardSection>
      )}
    </>
  )
}
