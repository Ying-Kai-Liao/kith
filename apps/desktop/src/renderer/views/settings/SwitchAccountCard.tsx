import type { SignInProvider } from '@shared/account-config'
import type { HeldAccount } from '@shared/ipc'
import { Button, CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SkyPatch } from '../../components/kith'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'

export interface SwitchAccountProps {
  accounts: HeldAccount[]
  /** The Clerk instance takes another signed-in account: the Add account row shows. */
  canAdd: boolean
  appleSignIn: boolean
  busy: boolean
  onSwitch: (sessionId: string) => void
  onAdd: (provider: SignInProvider) => void
}

/**
 * Settings › Account, under the identity row: one row per account held on this Mac (face, email, how it signs in, a check
 * on the current one; a click switches, no confirm), then Add account with the sign-in buttons in place. The profile menu's
 * "Switch account" submenu lists the same accounts. A failed switch shows "Couldn't switch: …" with the page's other errors.
 */
export function SwitchAccountCard({ accounts, canAdd, appleSignIn, busy, onSwitch, onAdd }: SwitchAccountProps) {
  return (
    <CardSection title="Switch account">
      {[
        ...accounts.map((a) => (
          <button key={a.sessionId} className="switch-account-row" disabled={busy} aria-current={a.current ? 'true' : undefined} onClick={() => !a.current && onSwitch(a.sessionId)}>
            {a.avatarURL ? <img src={a.avatarURL} alt="" className="switch-account-face" /> : <SkyPatch id={a.userId} size={28} />}
            <VStack grow className="settings-stack">
              <Text truncate>{a.email ?? 'Kith account'}</Text>
              {a.expired || a.signIn ? <Text size="caption" tone={a.expired ? 'attention' : 'secondary'}>{a.expired ? 'Sign in again' : a.signIn}</Text> : null}
            </VStack>
            <span className={`check-slot${a.current ? ' on' : ''}`}>
              <Icon name="checkmark" size={10} weight="semibold" />
            </span>
          </button>
        )),
        ...(canAdd
          ? [
              <HStack key="add" gap={8} className="switch-account-add">
                <Text grow>Add account</Text>
                {appleSignIn ? <Button kind="secondary" onClick={() => onAdd('apple')} disabled={busy}>Apple</Button> : null}
                <Button kind="secondary" onClick={() => onAdd('google')} disabled={busy}>Google</Button>
                <Button kind="secondary" onClick={() => onAdd('github')} disabled={busy}>GitHub</Button>
              </HStack>,
            ]
          : []),
      ]}
    </CardSection>
  )
}
