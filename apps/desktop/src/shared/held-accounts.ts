import type { HeldAccount } from './ipc'

/** The part of a Clerk session this needs; main's ClerkSession fits it. */
export interface HeldSession {
  id: string
  status: string
  /** Milliseconds since the epoch, as Clerk's Frontend API sends it. */
  expire_at?: number
  user?: {
    id: string
    image_url?: string
    primary_email_address_id?: string | null
    email_addresses?: { id: string; email_address: string }[]
    external_accounts?: { provider?: string }[]
  }
}

const SIGN_IN_NAMES: Record<string, string> = { apple: 'Apple', google: 'Google', github: 'GitHub' }

const isLive = (s: HeldSession, now: number) => s.status === 'active' && !(s.expire_at && s.expire_at <= now)
const isExpired = (s: HeldSession, now: number) => s.status === 'expired' || (s.status === 'active' && !isLive(s, now))

/** The session that is current: the one Clerk last made active if it still works, else the first that does. */
export function currentSession<T extends HeldSession>(sessions: readonly T[], lastActiveId: string | null | undefined, now: number): T | null {
  return sessions.find((s) => s.id === lastActiveId && isLive(s, now)) ?? sessions.find((s) => isLive(s, now)) ?? null
}

/**
 * The accounts held on this Mac, current first. One line per person: a session that works wins over one that ran out
 * (that one stays listed so choosing it can sign in again). Removed, ended and replaced sessions are not accounts.
 */
export function heldAccounts(sessions: readonly HeldSession[], lastActiveId: string | null | undefined, now: number): HeldAccount[] {
  const current = currentSession(sessions, lastActiveId, now)
  const byUser = new Map<string, HeldSession>()
  for (const s of sessions) {
    if (!s.user || !(isLive(s, now) || isExpired(s, now))) continue
    const kept = byUser.get(s.user.id)
    if (!kept || (isExpired(kept, now) && isLive(s, now)) || s.id === current?.id) byUser.set(s.user.id, s)
  }
  const held = [...byUser.values()].map((s): HeldAccount => {
    const user = s.user!
    const email = user.email_addresses?.find((e) => e.id === user.primary_email_address_id)?.email_address ?? user.email_addresses?.[0]?.email_address ?? null
    const provider = user.external_accounts?.[0]?.provider?.replace(/^oauth_/, '').toLowerCase()
    return {
      userId: user.id,
      sessionId: s.id,
      email,
      avatarURL: user.image_url?.startsWith('https://') ? user.image_url : null,
      signIn: (provider && SIGN_IN_NAMES[provider]) || null,
      expired: !isLive(s, now),
      current: s.id === current?.id,
    }
  })
  return held.sort((a, b) => Number(b.current) - Number(a.current))
}

/** Whether the switcher shows: signed in, and the build takes more than one account or already holds several. */
export const switchOffered = (signedIn: boolean, multiple: boolean, held: readonly HeldAccount[]) => signedIn && (multiple || held.length > 1)

/** The provider an account signs in with again, for one whose session ran out; null for an email code. */
export const reSignInProvider = (a: Pick<HeldAccount, 'signIn'>): 'apple' | 'google' | 'github' | null =>
  a.signIn === 'Apple' ? 'apple' : a.signIn === 'Google' ? 'google' : a.signIn === 'GitHub' ? 'github' : null
