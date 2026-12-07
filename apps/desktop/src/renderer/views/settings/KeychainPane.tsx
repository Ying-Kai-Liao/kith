import { keychainKeys } from '@shared/keys-rows'
import { CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import type { KeysStore } from '../../store/keys-store'

/** What a password manager's pane starts with: its icon, name and state. */
export function ManagerHeader({ icon, title, detail }: { icon: string; title: string; detail: string }) {
  return (
    <div className="keys-pane-head">
      <span className="keys-row-icon"><Icon name={icon} size={22} /></span>
      <span className="keys-row-text">
        <Text weight="semibold" tone="text">{title}</Text>
        {detail ? <Text size="caption" tone="secondary">{detail}</Text> : null}
      </span>
    </div>
  )
}

/** The Keychain pane: the names of the keys Kith keeps on this Mac. Never a value, and nothing to change here. */
export function KeychainPane({ store, onSelect }: { store: KeysStore; onSelect: (id: string) => void }) {
  const list = keychainKeys(store.keys, store.connectors)
  const unread = store.error !== null && list.length === 0
  return (
    <>
      <ManagerHeader icon="key" title="Keychain" detail="On this Mac" />
      <Text tone="secondary" className="keys-intro">Kith keeps keys on this Mac, encrypted with a key held in its Keychain. Agents use them without seeing them.</Text>
      <CardSection title={unread || list.length === 0 ? 'Keys' : `Keys · ${list.length}`} footer={list.length === 0 ? "Kith never shows a key's value." : "Kith never shows a key's value. Open a key to replace or delete it."}>
        {unread ? <Text tone="secondary">Couldn't read the keys.</Text> : null}
        {!unread && list.length === 0 ? (
          <span className="keys-row-text">
            <Text tone="text">No keys yet.</Text>
            <Text size="caption" tone="secondary">An agent asks you when it needs one.</Text>
          </span>
        ) : null}
        {list.map((k, i) => (
          <button key={`${k.id}:${i}`} className="keys-row-open" onClick={() => onSelect(k.id)}>
            <span className="keys-row-text">
              <Text tone="text" truncate>{k.title}</Text>
              <Text size="caption" tone="secondary" truncate>{k.subtitle}</Text>
            </span>
            <Icon name="chevron.right" size={10} />
          </button>
        ))}
      </CardSection>
    </>
  )
}
