// Dev-only gallery of Settings › Chat's Hidden agents row and its sheet, from static demo data (no host): the row, the
// sheet on one Mac, on two Macs (one offline), and empty. Taken by tools/screens.mjs for the Screens run, light and dark.
// Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { normalizeBot, type Computer } from '@shared/models'
import { CardSection } from '../components/Controls'
import { Icon } from '../components/Icon'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { HiddenAgentsList, hiddenCaption, type HiddenRow } from '../views/settings/HiddenAgents'
import '../views/settings/settings.css'
import '../views/settings/settings-window.css'

const mac = (id: string, name: string, device: string, color: string): Computer => ({ id, name, signKey: id, urls: [], device, color })
const studio = mac('studio', 'Studio', 'macstudio', 'blue')
const laptop = mac('laptop', 'MacBook', 'laptop', 'orange')
const bot = (id: string, name: string) => normalizeBot({ id, name, description: '', backend: 'claude', hidden: true })
const noop = () => {}

const one: HiddenRow[] = [bot('finance', 'Finance'), bot('seo', 'SEO'), bot('video', 'Video')].map((b) => ({ bot: b, computer: null, computerName: null, canUnhide: true }))
const two: HiddenRow[] = [
  { bot: bot('finance', 'Finance'), computer: studio, computerName: studio.name, canUnhide: true },
  { bot: bot('seo', 'SEO'), computer: studio, computerName: studio.name, canUnhide: true },
  { bot: bot('video', 'Video'), computer: laptop, computerName: laptop.name, canUnhide: false },
]

function Row({ count }: { count: number }) {
  return (
    <CardSection title="Chat">
      <button className="settings-row settings-nav-row">
        <VStack grow className="settings-stack">
          <span>Hidden agents</span>
          <Text size="caption" tone="secondary">{hiddenCaption(count)}</Text>
        </VStack>
        <Icon name="chevron.right" size={11} color="var(--secondary)" />
      </button>
    </CardSection>
  )
}

function Sheet({ rows }: { rows: HiddenRow[] }) {
  return (
    <div style={{ width: 460, paddingBottom: 12, background: 'var(--surface, var(--bg))', borderRadius: 14, boxShadow: '0 0 0 1px var(--separator, #8883)' }}>
      <div style={{ padding: '16px 16px 8px' }}>
        <Text as="h3" size="body" weight="semibold" tone="text">Hidden agents</Text>
      </div>
      <div className="settings-devices-body"><HiddenAgentsList rows={rows} onUnhide={noop} /></div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ padding: 24, display: 'flex', flexDirection: 'column', gap: 24, width: 520 }}>
    <Row count={3} />
    <Row count={0} />
    <Sheet rows={one} />
    <Sheet rows={two} />
    <Sheet rows={[]} />
  </div>,
)
