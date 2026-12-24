import { useState } from 'react'
import { guestSites, websitesShown } from '@shared/kith-access'
import type { AccessGrant } from '@shared/kith-info'
import { Button, Spinner } from '../../../components/Controls'
import { Icon } from '../../../components/Icon'
import { useStore } from '../../../store/context'
import { AddWebsiteSheet } from './AddWebsiteSheet'
import type { AccessLedger } from './use-access-ledger'

/**
 * The websites every guest of this agent may connect to (ledger rows of kind `domain`, person `*`). The owner's have a
 * Remove; the ones the agent's package declares can't be taken away here. A host without `addGuestSite` is only known by
 * its refusal, after which the Add row goes and the list stays.
 */
export function Websites({ agent, ledger }: { agent: string; ledger: AccessLedger }) {
  const store = useStore()
  const [adding, setAdding] = useState(false)
  const [canAdd, setCanAdd] = useState(true)
  const [removing, setRemoving] = useState<string | null>(null)
  const [failed, setFailed] = useState<string | null>(null)
  const sites = guestSites(ledger.grants ?? [])
  if (ledger.hidden || !websitesShown(sites, ledger.people)) return null
  const remove = async (g: AccessGrant) => {
    if (removing) return
    setRemoving(g.key)
    setFailed(null)
    try {
      await ledger.remove(g)
    } catch {
      setFailed(g.target)
    }
    setRemoving(null)
  }
  return (
    <section className="details-section">
      <span className="details-section-title">Websites</span>
      <div className="outlined-card kith-card">
        {ledger.grants === null ? (
          ledger.error ? <p className="kith-muted kith-failed" role="alert">Couldn't read this.</p>
            : <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Loading…</p>
        ) : !sites.length ? (
          <p className="kith-muted">None yet. When someone else's chat with {agent} needs one, you're asked.</p>
        ) : sites.map((s) => {
          const packaged = s.approvedBy === 'package'
          return (
            <div key={s.key} className="kith-model kith-access-row">
              <Icon name="globe" size={14} color="var(--secondary)" />
              <div className="kith-access-text kith-site">
                <span className="kith-ellipsis" title={s.target}>{s.target}</span>
                <span className="kith-muted">{packaged ? `Comes with ${agent}` : 'Added by you'}</span>
              </div>
              {packaged ? null : <Button kind="secondary" disabled={removing !== null || store.isOffline} onClick={() => void remove(s)}>{removing === s.key ? 'Removing…' : 'Remove'}</Button>}
            </div>
          )
        })}
        {failed ? <span className="kith-failed" role="alert">Couldn't remove {failed}. Try again.</span> : null}
        {canAdd && ledger.grants !== null ? (
          <div className="kith-model kith-access-row">
            <Button kind="secondary" disabled={store.isOffline} onClick={() => setAdding(true)}>+ Add a website</Button>
          </div>
        ) : null}
        {sites.length ? <small className="kith-muted">For everyone {agent} is shared with, its commands can download from and upload to these without asking you. Opening a page, even on one of them, may still ask. Changes apply from their next message.</small> : null}
      </div>
      <AddWebsiteSheet
        open={adding}
        listed={sites.map((s) => s.target)}
        disabled={store.isOffline}
        onClose={() => setAdding(false)}
        onAdd={ledger.addSite}
        onUnsupported={() => setCanAdd(false)}
      />
    </section>
  )
}
