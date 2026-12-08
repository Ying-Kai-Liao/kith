import { keychainLine } from '@shared/keys-rows'
import { CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'

/** The two ids a password manager's row selects with; the Services rows use `service:` and `connector:` ids. */
export const KEYCHAIN = 'manager:keychain'
export const ONE_PASSWORD = 'manager:onepassword'

/** Settings › Keys, Password managers: Keychain and 1Password, each opening its pane. `keychainCount` is null when unread. */
export function PasswordManagers({ keychainCount, onePassword, current, onSelect }: {
  keychainCount: number | null
  /** The 1Password row's subtitle; empty while unread. */
  onePassword: string
  current: string | null
  onSelect: (id: string) => void
}) {
  return (
    <CardSection title="Password managers" footer="Every key is kept in one of these. Agents use keys without seeing them.">
      {[
        { id: KEYCHAIN, icon: 'key', title: 'Keychain', subtitle: keychainLine(keychainCount) },
        { id: ONE_PASSWORD, icon: 'lock.shield', title: '1Password', subtitle: onePassword },
      ].map((m) => (
        <div key={m.id} className={`keys-row${current === m.id ? ' selected' : ''}`}>
          <button className="keys-row-open" onClick={() => onSelect(m.id)} aria-pressed={current === m.id}>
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
  )
}
