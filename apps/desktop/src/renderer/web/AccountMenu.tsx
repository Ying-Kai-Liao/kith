import { Button } from '../components/Controls'
import { useAccount } from '../store/account'
import { NameCard } from '../views/settings/NameCard'

/** The header's account menu, the web app's account page: who is signed in, their name, and sign out. */
export function AccountMenu({ onSignOut }: { onSignOut: () => void }) {
  const acct = useAccount()
  return (
    <div className="web-menu" role="menu">
      <p className="web-fine">{acct.user?.email ?? 'Signed in'}</p>
      {/* The card's rules are the Settings window's and its sheets'. */}
      <div className="settings-sheet web-menu-name">
        <NameCard />
      </div>
      <Button kind="secondary" onClick={onSignOut}>Sign out</Button>
    </div>
  )
}
