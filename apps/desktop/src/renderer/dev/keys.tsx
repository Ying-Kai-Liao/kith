// Dev-only: the Password managers section of Settings › Keys as it is on main (one static row), for the before shot.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { CardSection } from '../components/Controls'
import { Icon } from '../components/Icon'
import { Text } from '../components/Text'
import '../views/settings/keys.css'

function Before({ onePassword }: { onePassword: string }) {
  return (
    <div className="keys-split" style={{ margin: '0 24px 40px' }}>
      <div className="keys-list">
        <CardSection title="Password managers" footer="Connect 1Password in Marketplace › Credentials.">
          <div className="keys-row">
            <span className="keys-row-open static">
              <span className="keys-row-icon"><Icon name="lock.shield" size={18} /></span>
              <span className="keys-row-text">
                <Text tone="text">Password managers</Text>
                <Text size="caption" tone="secondary" truncate>{onePassword || 'Not connected'}</Text>
              </span>
            </span>
          </div>
        </CardSection>
      </div>
      <div className="keys-pane"><Text tone="secondary">Select a key to see who has it.</Text></div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ paddingTop: 24 }}>
    <Before onePassword="1Password · Connected · 2 keys come from it" />
    <Before onePassword="" />
  </div>,
)
