import type { CloudFailure } from './relay'

// Delete account: what the question says and what an answer means. The words are designer's (2026-12-31); the iPhone has the
// same ones in KithKit's DeleteAccount.swift.

export interface DeletePreview {
  macs: string[]
  sharers: { userId: string; name: string | null }[]
  people: { userId: string; name: string | null }[]
  bots: string[]
}

/** Who linked a chat app on the account's computers; `all` false when one of them couldn't be asked. */
export interface LinkedChats {
  people: { name: string; chats: string[] }[]
  all: boolean
}

/** What the app knows by itself, for when the names can't be loaded. */
export interface DeleteFallback {
  macs: string[]
  shared: boolean
}

export interface DeleteWords {
  goes: string[]
  /** Who loses access; null when nobody was invited. Said without names when they aren't known, never left out for an owner. */
  loses: { text: string; faces: { id: string; name: string }[] } | null
  stays: string[]
}

const CHATS: Record<string, string> = { telegram: 'Telegram', discord: 'Discord', slack: 'Slack' }

const and = (names: string[]) => (names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`)
const some = (names: string[], shown: number) => (names.length <= shown ? and(names) : `${names.slice(0, 2).join(', ')} and ${names.length - 2} more`)
const macNames = (macs: string[]) => (macs.length > 2 ? `your ${macs.length} Macs` : and(macs))

export function deleteWords(preview: DeletePreview | null, known: DeleteFallback, linked: LinkedChats): DeleteWords {
  const macs = preview?.macs ?? known.macs
  const goes = ['Your name, email and photo, and your chats with people.']
  const sharers = preview?.sharers ?? []
  if (preview ? sharers.length : known.shared) {
    const names = sharers.flatMap((s) => (s.name ? [s.name] : []))
    goes.push(
      names.length === sharers.length && names.length > 0 && names.length < 3
        ? `Your access to ${and(names.map((n) => `${n}’s`))} agents and groups.`
        : 'Your access to agents and groups shared with you.',
    )
  }
  if (macs.length) goes.push(`Reaching ${macNames(macs)} from your phone and the web.`)

  let loses: DeleteWords['loses'] = null
  const everyone = { text: 'Everyone you invited loses access to your agents and groups in Kith.', faces: [] }
  if (preview) {
    const all = [...preview.people.map((p) => ({ id: p.userId, name: p.name })), ...preview.bots.map((name) => ({ id: `bot:${name}`, name }))]
    const named = all.flatMap((p) => (p.name ? [{ id: p.id, name: p.name }] : []))
    if (all.length && named.length < all.length) loses = everyone
    else if (all.length) loses = { text: `${some(named.map((p) => p.name), 3)} ${all.length === 1 ? 'loses' : 'lose'} access to your agents and groups in Kith.`, faces: named.slice(0, 3) }
  } else if (macs.length) loses = everyone

  const stays: string[] = []
  if (macs.length) stays.push(`Your agents, their chats and your files, on ${macNames(macs)}.`)
  const inChats = linked.people.filter((p) => p.chats.length)
  if (macs.length && !linked.all) stays.push('Anyone who linked Telegram, Discord or Slack can still use your agents there.')
  else if (inChats.length) {
    const apps = Object.keys(CHATS).filter((c) => inChats.some((p) => p.chats.includes(c)))
    stays.push(`${some(inChats.map((p) => p.name), 2)} can still use your agents in ${and(apps.map((c) => CHATS[c]!))}.`)
  }
  stays.push('Messages you sent, for the people who got them.')
  return { goes, loses, stays }
}

export type DeleteOutcome = { kind: 'deleted'; appleLeft: boolean } | { kind: 'failed'; offline: boolean } | { kind: 'unsure' }

export type DeleteAnswer = { ok: true; appleLeft: boolean | null } | { ok: false; error: CloudFailure }

/** The cloud's own refusals, all from before the login goes. Any other error answer (a proxy's, a crash) proves nothing. */
const REFUSED = ['badRequest', 'unauthenticated', 'forbidden', 'notFound', 'rateLimited', 'internal']

/**
 * What the answer to a delete means. "Failed" promises the account still works, so it is said only when the request never
 * left or the cloud itself refused it, and never again after a try whose answer was lost: that one may have landed.
 */
export function deleteOutcome(res: DeleteAnswer, unsureBefore: boolean): DeleteOutcome {
  if (res.ok) return { kind: 'deleted', appleLeft: res.appleLeft === true }
  const { code, unsent } = res.error
  if (code === 'accountDeleted') return { kind: 'deleted', appleLeft: false }
  if (unsureBefore) return { kind: 'unsure' }
  if (unsent) return { kind: 'failed', offline: code === 'unreachable' }
  return REFUSED.includes(code) ? { kind: 'failed', offline: false } : { kind: 'unsure' }
}

/**
 * One try. `unsettled` holds the accounts whose delete was sent and never settled. It outlives the card and the app: noted
 * before the request goes, and dropped only when the account is known to be deleted or that first try surely did nothing.
 */
export async function tryDelete(
  userId: string,
  unsettled: { get(): string[]; set(ids: string[]): void },
  send: () => Promise<DeleteAnswer>,
  stillHeld: () => Promise<boolean>,
): Promise<DeleteOutcome> {
  const unsureBefore = unsettled.get().includes(userId)
  if (!unsureBefore) unsettled.set([...unsettled.get(), userId])
  let outcome = deleteOutcome(await send(), unsureBefore)
  // After a lost answer the account may be gone, and its session with it: then the sign-in service no longer lists it.
  if (outcome.kind === 'unsure' && unsureBefore && !(await stillHeld())) outcome = { kind: 'deleted', appleLeft: false }
  if (outcome.kind !== 'unsure') unsettled.set(unsettled.get().filter((id) => id !== userId))
  return outcome
}

/** What the card says after a try. `left` is the account this device uses now, when a second one took over. */
export function outcomeWords(o: DeleteOutcome, macs: string[], left: string | null): string {
  if (o.kind === 'unsure') return 'No answer from Kith. Your account may already be deleted. Try again to make sure.'
  if (o.kind === 'failed') return `Couldn’t delete your account. ${o.offline ? 'No connection.' : 'Kith had a problem.'} Nothing was deleted, and your account still works.`
  const out = ['Your account is deleted.']
  if (macs.length) out.push(`Your agents and chats are still on ${macNames(macs)}.`)
  if (left) out.push(`You’re now using ${left}.`)
  else if (!macs.length) out.push('You’re signed out on all your devices.')
  if (o.appleLeft) out.push('To finish, open Settings on your iPhone, your name, Sign in with Apple, and remove Kith.')
  return out.join(' ')
}

/** Errors from before a connection existed: nothing of the request left this computer. */
const NO_CONNECTION = ['ENOTFOUND', 'EAI_AGAIN', 'ECONNREFUSED', 'ENETUNREACH', 'EHOSTUNREACH', 'ENETDOWN', 'EADDRNOTAVAIL', 'UND_ERR_CONNECT_TIMEOUT']

/** Whether a failed fetch never reached the other side; false when that can't be told. */
export function neverSent(error: unknown): boolean {
  const cause = (error as { cause?: { code?: unknown; errors?: { code?: unknown }[] } } | null)?.cause
  const codes = cause?.errors?.length ? cause.errors.map((e) => e.code) : [cause?.code]
  return codes.every((c) => typeof c === 'string' && NO_CONNECTION.includes(c))
}
