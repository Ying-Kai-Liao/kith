// Dev-only gallery of Settings › Account's "Switch account" card (`/switch.html`): two accounts with Add account, a held
// account whose session ran out with the "Couldn't switch" error, and a build that holds two but takes no more. Static data,
// no main process. Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { HeldAccount } from '@shared/ipc'
import { SkyPatch } from '../components/kith'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { SwitchAccountCard } from '../views/settings/SwitchAccountCard'
import '../views/settings/settings-window.css'

const held = (userId: string, email: string, signIn: string | null, over: Partial<HeldAccount> = {}): HeldAccount =>
  ({ userId, sessionId: `s-${userId}`, email, avatarURL: null, signIn, expired: false, current: false, ...over })

const noop = () => {}

/** The identity row above the card, as the Account page draws it. */
function Scene({ accounts, canAdd, error }: { accounts: HeldAccount[]; canAdd: boolean; error?: string }) {
  const me = accounts.find((a) => a.current)!
  return (
    <div className="settings-win" style={{ display: 'block', height: 'auto', width: 620, padding: '24px 30px' }}>
      <div className="settings-win-content">
        <div className="settings-identity">
          <SkyPatch id={me.userId} size={48} />
          <VStack grow className="settings-stack">
            <Text truncate weight="semibold">{me.email}</Text>
            <Text size="caption" tone="secondary">Reach your computers from anywhere</Text>
          </VStack>
        </div>
        {error ? <Text as="div" size="caption" tone="attention">{error}</Text> : null}
        <SwitchAccountCard accounts={accounts} canAdd={canAdd} appleSignIn busy={false} onSwitch={noop} onAdd={noop} />
      </div>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)' }}>
    <Scene accounts={[held('a', 'kai@example.com', 'Apple', { current: true }), held('b', 'ying@example.com', 'Google')]} canAdd />
    <Scene
      accounts={[held('a', 'kai@example.com', 'Apple', { current: true }), held('b', 'ying@example.com', 'Google', { expired: true }), held('c', 'work@example.com', 'GitHub')]}
      canAdd
      error="Couldn't switch: Check your connection and try again."
    />
    <Scene accounts={[held('a', 'kai@example.com', 'Apple'), held('b', 'ying@example.com', 'Google', { current: true })]} canAdd={false} />
  </div>,
)
