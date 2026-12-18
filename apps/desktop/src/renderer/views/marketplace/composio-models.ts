// What the Composio screens decide from the host's rows; no React here so it can be tested.

/** The id the host gives an installed Composio app (kept off screen). */
export const composioConnectorId = (slug: string) => `composio-${slug}`

/** The app's slug from an installed connector's id, or null when it isn't a Composio one. */
export const composioSlug = (connectorId: string) => (connectorId.startsWith('composio-') ? connectorId.slice('composio-'.length) : null)

/** A Composio app as the screens use it: from the toolkit list or from an installed connector. */
export interface ManagedApp {
  slug: string
  name: string
  logo?: string | null
  /** Composio says the sign-in expired or failed (null when fine). */
  needsSignIn?: boolean | null
  /** The account's email, when Composio sends it: top level on installed rows. */
  accountLabel?: string | null
  /** Toolkit rows keep it here instead. */
  connection?: { id?: string; status?: string; accountLabel?: string | null } | null
}

/** The account's email from either wire shape (installed row or toolkit row); null when Composio sent none. */
export const accountOf = (app: Pick<ManagedApp, 'accountLabel' | 'connection'>): string | null => app.accountLabel || app.connection?.accountLabel || null

export type AppState = 'notConnected' | 'connected' | 'signedOut'

export function appState(app: { connection?: { status?: string } | null; needsSignIn?: boolean | null }): AppState {
  if (app.needsSignIn === true) return 'signedOut'
  return app.connection?.status === 'active' ? 'connected' : 'notConnected'
}

/** Composio's description cut at its first sentence; empty when there is none (never the slug). */
export function firstSentence(description: string | null | undefined): string {
  const text = (description ?? '').trim().replace(/\s+/g, ' ')
  const end = text.search(/[.!?](\s|$)/)
  return end === -1 ? text : text.slice(0, end + 1)
}

/** Words that end in a full stop without ending the sentence ("v1.2" never does: its stop is inside the word). */
const ABBREVIATIONS = new Set(['e.g.', 'i.e.', 'etc.', 'vs.', 'approx.', 'incl.'])

/**
 * A row subtitle is a whole phrase or nothing (designer rule 2026-12-03). The candidates, longest first: the first
 * sentence without its stop, then its first clause (up to , ; — or ( ) when that is two words or more. The row shows
 * the first that fits one line at its real width and no line when none does; never an ellipsis, never a cut mid-phrase.
 */
export function subtitleCandidates(description: string | null | undefined): string[] {
  const taken: string[] = []
  for (const word of (description ?? '').split(/\s+/).filter(Boolean)) {
    taken.push(word)
    if (/[.!?]$/.test(word) && !ABBREVIATIONS.has(word.toLowerCase())) break
  }
  const sentence = taken.join(' ').replace(/[.!?\s]+$/, '')
  if (!sentence) return []
  // A comma inside a number ("1,000") is not a clause break.
  const clause = sentence.match(/^(.*?)(?:,(?!\d)|;|—|\()/)?.[1].trim()
  return clause && clause.split(' ').length >= 2 ? [sentence, clause] : [sentence]
}

/** "a", "a and b", "a, b and c". */
export function joinNames(names: readonly string[]): string {
  if (names.length <= 1) return names.join('')
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** The Disconnect dialog's message; the Installed list's remove uses the same one. */
export function disconnectMessage(app: string, agents: readonly string[]): string {
  const holders = agents.length ? `${joinNames(agents)} ${agents.length === 1 ? 'loses' : 'lose'} it.` : 'No agent uses it now.'
  return `Composio forgets your ${app} sign-in. ${holders}`
}

/** The remove-key dialog's message: who loses what. */
export function removeKeyMessage(agents: readonly string[], apps: readonly string[]): string {
  if (apps.length === 0) return 'No apps are connected through it.'
  const who = agents.length ? joinNames(agents) : 'Agents'
  return `${who} lose ${joinNames(apps)} until you add a key again.`
}

/** The host's remove error is a whole sentence; this one means some of the app was removed, so removing it again finishes it. */
export const disconnectedButLeft = (message: string) => message.startsWith("Couldn't finish removing")

/** A row of the toolkit list: the screens need the connection and description too. */
export interface AppRow extends ManagedApp {
  description?: string | null
}

/** The apps loaded so far and where the next page starts (null at the end). */
export interface AppsPage {
  items: AppRow[]
  next: string | null
}

export const emptyApps = (): AppsPage => ({ items: [], next: null })

/** Adds the page after the loaded ones; an app the host repeats across pages shows once. */
export function moreApps(page: AppsPage, items: AppRow[], next: string | null): AppsPage {
  const known = new Set(page.items.map((a) => a.slug))
  return { items: [...page.items, ...items.filter((a) => !known.has(a.slug) && (known.add(a.slug), true))], next }
}
