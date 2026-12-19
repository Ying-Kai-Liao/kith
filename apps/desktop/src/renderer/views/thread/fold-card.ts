import type { Entry } from '../../../shared/models.ts'
import { isConnectCard } from '../../../shared/connect-card.ts'
import { isSecretCard } from '../../../shared/secret-card.ts'
import { limitOf, limitOutcome } from '../../../shared/usage-limits.ts'
import { permissionOutcome } from './permission-outcome.ts'

export interface Fold {
  /** A green check; false is a red x (denied, not now, expired). */
  ok: boolean
  text: string
  /** Nobody answered: the pill reads muted. */
  muted?: boolean
}

/** A pill's words as the bold answer and the rest: "Allowed" + " npm test", or the part before " · " ("Yes" + " · Ship it?"). */
export function foldParts(text: string): { lead: string; rest: string } {
  const dot = text.indexOf(' · ')
  const at = dot >= 0 ? dot : text.indexOf(' ')
  return at > 0 ? { lead: text.slice(0, at), rest: text.slice(at) } : { lead: text, rest: '' }
}

/** The one pill line an answered or finished card shrinks to ("Allowed npm test"); null while it is pending. */
export function foldOf(entry: Entry): Fold | null {
  const d = entry.data
  // The Connect card shrinks to its own one-row state, not a pill.
  if (isConnectCard(entry)) return null
  if (isSecretCard(entry)) {
    const s = d.secret!
    const kind = d.card === 'account' ? 'access' : 'key'
    if (s.state === 'pending') return null
    if (s.state === 'saved') return { ok: true, text: d.card === 'account' ? `Allowed ${s.service}${s.account ? ` · ${s.account}` : ''}` : `Saved the key for ${s.profile ?? s.service}` }
    if (s.state === 'denied') return { ok: false, text: `Not now · ${s.service} ${kind}` }
    return { ok: false, text: `Expired · ${s.service} ${kind}` }
  }
  if (d.status === 'pending' || !d.status) return null
  if (limitOf(entry)) return { ok: !(d.status === 'cancelled' || d.selected === 'stop'), text: limitOutcome(entry) }
  const what = d.title ?? ''
  const chosen = d.options?.find((o) => o.optionId === d.selected)
  if (d.status === 'answered') {
    switch (chosen?.kind) {
      case 'allow_once':
        return { ok: true, text: `Allowed ${what}`.trim() }
      case 'allow_session':
        return { ok: true, text: what ? `${permissionOutcome(entry)} · ${what}` : permissionOutcome(entry) }
      case 'allow_always':
        return { ok: true, text: `Always allowed ${what}`.trim() }
      case 'reject_once':
        return { ok: false, text: `Denied ${what}`.trim() }
      case 'reject_always':
        return { ok: false, text: `Never allowed ${what}`.trim() }
    }
  }
  if (d.status !== 'answered') return { ok: false, muted: true, text: what ? `No answer · ${what}` : 'No answer' }
  const outcome = permissionOutcome(entry)
  return { ok: true, text: what ? `${outcome} · ${what}` : outcome }
}
