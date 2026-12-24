import { useState } from 'react'
import { peopleGroups, personTitle } from '@shared/kith-access'
import { accessGrantText, type AccessGrant } from '@shared/kith-info'
import { Button, Spinner } from '../../../components/Controls'
import { spendLine } from '../../usage/PeopleBudgets'
import type { AccessLedger } from './use-access-ledger'

const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/**
 * Who may use this agent (`accessLedger {agent}`): each person with what they may reach beyond the box or use as their
 * own account in every run, a Remove that takes one away before their next run, and their spend and limit here
 * (`agentPeople`, when the host has it). Websites everyone may reach are in their own section. A member (403) or an older
 * host (404) sees nothing.
 */
export function AccessGrants({ ledger, title = 'People' }: { ledger: AccessLedger; title?: string }) {
  const { grants, people, peopleRead, names } = ledger
  const [removing, setRemoving] = useState<string | null>(null)
  const [removeError, setRemoveError] = useState<string | null>(null)
  if (ledger.hidden) return null
  const remove = async (g: AccessGrant) => {
    if (removing) return
    setRemoving(g.key)
    setRemoveError(null)
    try {
      await ledger.remove(g)
    } catch (e) {
      setRemoveError(message(e))
    }
    setRemoving(null)
  }
  const error = removeError ?? ledger.error
  const groups = grants ? peopleGroups(grants, people, names) : []
  return (
    <section className="details-section">
      <span className="details-section-title">{title}</span>
      <div className="outlined-card kith-card">
        {(grants === null || (!groups.length && !peopleRead)) && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Loading…</p> : null}
        {grants && peopleRead && !groups.length ? <p className="kith-muted">Only you use this agent</p> : null}
        {groups.map((p) => {
          const spend = p.person === '*' ? null : spendLine(people, p.person)
          return (
            <div key={p.person} className="kith-access-person">
              <strong className="kith-ellipsis">{personTitle(p)}</strong>
              {spend ? <span className="kith-muted">{spend}</span> : null}
              {p.grants.map((g) => (
                <div key={g.key} className="kith-model kith-access-row">
                  <div className="kith-access-text">
                    <span className="kith-ellipsis" title={g.target}>{accessGrantText(g)}</span>
                    {g.since !== null ? <span className="kith-muted">since {new Date(g.since).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' })}</span> : null}
                  </div>
                  <Button kind="secondary" disabled={removing !== null} onClick={() => void remove(g)}>{removing === g.key ? 'Removing…' : 'Remove'}</Button>
                </div>
              ))}
            </div>
          )
        })}
        {error ? <span className="kith-failed" role="alert">{grants ? 'Not removed' : "Couldn't read this"}: {error}</span> : null}
        {groups.some((g) => g.grants.length) ? <small className="kith-muted">Kept until removed. A removed one is gone from their next run.</small> : null}
      </div>
    </section>
  )
}
