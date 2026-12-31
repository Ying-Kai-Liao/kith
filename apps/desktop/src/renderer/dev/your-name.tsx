// Dev-only: Settings › Account with the "Your name" card (`/your-name.html`, `?s=none|editing|failed`, `?web` for the web
// app's account menu). The states are reached by pressing the card's own buttons. Invented people, no main process. Taken by
// tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { NAME_SAVE_FAILED } from '@shared/account-name'
import { SkyPatch } from '../components/kith'
import { Button } from '../components/Controls'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { account } from '../store/account'
import { NameCard } from '../views/settings/NameCard'
import { SwitchAccountCard } from '../views/settings/SwitchAccountCard'
import { AccountMenu } from '../web/AccountMenu'
import '../views/settings/settings-window.css'
import '../web/web.css'

const query = new URLSearchParams(location.search)
const scene = query.get('s') ?? 'named'
const email = 'ines@example.com'

// The two calls the card makes, faked: a re-read that finds nothing new and a save that fails.
Object.assign(window, { kith: { account: { refresh: async () => null, setName: async () => NAME_SAVE_FAILED }, cloud: {} } })
account.user = { userId: 'user-ines', email, avatarURL: null, photos: [], name: scene === 'none' ? null : 'Ines Duarte', hasImage: false }

const noop = () => {}

createRoot(document.getElementById('root')!).render(
  query.has('web') ? (
    <div style={{ position: 'relative', height: 420 }}>
      <AccountMenu onSignOut={noop} />
    </div>
  ) : (
    <div className="settings-win" style={{ display: 'block', height: 'auto', width: 600, padding: '24px 30px' }}>
      <div className="settings-win-content">
        <div className="settings-identity">
          <SkyPatch id="user-ines" size={48} />
          <VStack grow className="settings-stack">
            <Text truncate weight="semibold">{email}</Text>
            <Text size="caption" tone="secondary">Reach your computers from anywhere</Text>
          </VStack>
          <Button kind="secondary">Change photo</Button>
          <Button kind="secondary">Sign out</Button>
        </div>
        <NameCard />
        <SwitchAccountCard accounts={[{ userId: 'user-ines', sessionId: 's-ines', email, avatarURL: null, signIn: 'Google', expired: false, current: true }]} canAdd appleSignIn busy={false} onSwitch={noop} onAdd={noop} />
      </div>
    </div>
  ),
)

if (scene === 'editing' || scene === 'failed') setTimeout(() => {
  const press = (label: string) => [...document.querySelectorAll('button')].find((b) => b.textContent === label)?.click()
  press('Edit')
  setTimeout(() => {
    // React reads the value through the element's own setter, so a plain assignment would not be noticed.
    const input = document.querySelector<HTMLInputElement>('.name-card-field')!
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, 'Inês Duarte')
    input.dispatchEvent(new Event('input', { bubbles: true }))
    if (scene === 'failed') setTimeout(() => press('Save'), 100)
  }, 100)
}, 200)
