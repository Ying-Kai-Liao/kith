import type { MyAccounts, OwnAccount } from '@shared/host-contract.gen'
import type { GrantedAgent } from '@shared/mac-role'

export type Level = 'Can ask' | 'Can work'

/** The two sharing levels: guest asks and gets answers; member also runs tools and code on the owner's computer. */
export const levelLabel = (role: GrantedAgent['role'] | null | undefined): Level | null =>
  role === 'member' ? 'Can work' : role === 'guest' ? 'Can ask' : null

export const LEVELS_EXPLAINED = "Can ask: answers questions, changes nothing. Can work: makes things for you on the owner's Mac."

export interface SharedAgentRow {
  key: string
  name: string
  level: Level | null
}

/** Rows for the agents given to this account, "Can work" first, then by name. Level is null when the host gave no role. */
export function sharedAgentRows(granted: readonly { agent: string; name: string | null; role?: GrantedAgent['role'] }[]): SharedAgentRow[] {
  return granted
    .map((g) => ({ key: g.agent, name: g.name ?? g.agent, level: levelLabel(g.role) }))
    .sort((a, b) => Number(b.level === 'Can work') - Number(a.level === 'Can work') || a.name.localeCompare(b.name))
}

/** What the client can't read from its store yet (rooms shared with this account). */
export interface SharedWithYouProvider {
  rooms(computerId: string): string[]
}

// backend later: the real provider reads rooms shared with this account from the host.
export const mockSharedWithYou: SharedWithYouProvider = { rooms: () => [] }

// ---- The guest's own accounts (docs/plans/guest-own-connectors.md; the designer's guest-accounts spec) ----

/** The apps a guest can connect from here. The host knows the same list; one it doesn't know refuses the connect. */
export const CONNECTORS: readonly { connector: string; name: string }[] = [{ connector: 'composio-googledrive', name: 'Google Drive' }]

/** Where the guest takes back what Google was given. */
export const GOOGLE_CONNECTIONS_URL = 'https://myaccount.google.com/connections'

export const serviceName = (connector: string): string =>
  CONNECTORS.find((c) => c.connector === connector)?.name ??
  connector.replace(/^composio-/, '').replace(/[-_]+/g, ' ').replace(/^./, (c) => c.toUpperCase())

export type AccountState = 'notConnected' | 'connecting' | 'connected' | 'signedOut' | 'failed' | 'off'

export interface AccountRow {
  connector: string
  name: string
  state: AccountState
  /** The guest's own email, only ever from their own reply. */
  email: string | null
  /** Agents that use this account. */
  usedBy: string[]
}

export interface UseWithRow {
  agent: string
  name: string
  /** The owner's switch: without it the row has no control. */
  allowed: boolean
  on: boolean
}

export interface AccountsView {
  /** "Your accounts" stays hidden until the owner allows it on a share (or the guest still has an account). */
  visible: boolean
  rows: AccountRow[]
  /** The shared agents the owner allows accounts on: a connect needs one. */
  allowed: string[]
}

/** The page's rows from `myAccounts`: one per app the guest can connect, in the state the host reports and the switch allows. */
export function accountsView(data: MyAccounts | null): AccountsView {
  const agents = data?.agents ?? []
  const accounts = data?.accounts ?? []
  const allowed = agents.filter((a) => a.allowed).map((a) => a.agent)
  if (!data || (allowed.length === 0 && accounts.length === 0)) return { visible: false, rows: [], allowed }
  const rowOf = (a: OwnAccount): AccountRow => ({
    connector: a.connector,
    name: a.name || serviceName(a.connector),
    // The owner's switch is off for every agent: nothing of this account is in use, whatever Google says.
    state: allowed.length === 0 && a.state !== 'connecting' ? 'off' : a.state,
    email: a.email ?? null,
    usedBy: a.usedBy,
  })
  const rows = CONNECTORS.map(({ connector, name }): AccountRow => {
    const have = accounts.find((a) => a.connector === connector)
    return have ? { ...rowOf(have), name } : { connector, name, state: 'notConnected', email: null, usedBy: [] }
  }).concat(accounts.filter((a) => !CONNECTORS.some((c) => c.connector === a.connector)).map(rowOf))
  return { visible: true, rows, allowed }
}

/** One row per shared agent for an account's Use with: a switch when the owner allows it, else a line with no control. */
export function useWithRows(data: MyAccounts | null, row: AccountRow, agentName: (agent: string) => string): UseWithRow[] {
  return (data?.agents ?? []).map((a) => ({ agent: a.agent, name: agentName(a.agent), allowed: a.allowed, on: a.allowed && row.usedBy.includes(a.agent) }))
}

/** The line under an account's name on the page. */
export function accountLine(row: AccountRow, owner: string): string {
  switch (row.state) {
    case 'notConnected': return 'Not connected'
    case 'connecting': return 'Waiting for Google…'
    case 'connected': return row.email ? `${row.email} · read only` : 'Connected · read only'
    case 'signedOut': return 'Signed out at Google'
    case 'failed': return "Signing in didn't finish"
    case 'off': return `${owner} turned this off`
  }
}

/** The action a row offers: Connect, Sign in again, Try again (a sign-in that didn't finish), or Ask <owner> (a button). */
export const accountAction = (state: AccountState): 'Connect' | 'Sign in' | 'Try again' | 'Ask' | null =>
  state === 'notConnected' ? 'Connect' : state === 'signedOut' ? 'Sign in' : state === 'failed' ? 'Try again' : state === 'off' ? 'Ask' : null

export const yourAccountsFoot = (owner: string) => `Only agents ${owner} allows can use them, in your chats only.`
export const ownerDecidesLine = (owner: string) => `${owner} decides which agents can use your accounts.`
export const askOwnerDraft = (agent: string, service: string) => `Could ${agent} use my ${service} again?`
export const DISCONNECTED_TOAST = 'Disconnected. The sign-in is deleted.'
export const removedLine = (owner: string) => `${owner} stopped sharing agents with you. Your Google Drive sign-in was deleted from ${owner}'s side.`

/** The connect dialog's lines. One agent on is named; two or more read as "<owner>'s agents", so the copy follows the switches. */
export const connectLines = (agents: readonly string[], service: string, owner: string, computer: string) => {
  const drive = service === 'Google Drive' ? 'Drive' : service
  const many = agents.length > 1
  const who = many ? `${owner}'s agents` : agents[0] ?? 'the agent'
  const they = many ? 'They' : who
  const reads = many ? 'What they read' : `What ${who} reads`
  return {
    title: `Let ${who} read your ${service}`,
    read: { head: 'Read only', body: `${they} can find and read files. ${many ? "They can't" : "It can't"} change, share or delete them.` },
    chats: { head: 'In your chats only', body: `Not in ${owner}'s chats, rooms or anyone else's.` },
    kept: { head: `Kept on ${owner}'s side`, body: `${reads} is saved on ${computer}. The sign-in sits in ${owner}'s Composio account, so ${owner} could open your ${drive} too.` },
    fine: 'Google will ask you to allow Composio, the service Kith signs in with. Take it back any time, here or at Google.',
  }
}

/** "designer", "designer and coder", "designer, coder and pacer". */
export function agentList(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? ''
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** What an account says about who uses it. */
export const usedByLine = (names: readonly string[]) => (names.length === 0 ? 'Used by no agent' : `Used by ${agentList(names)}`)

/**
 * The chat with the owner: the one live contact who is the owner's user, or who has the computer the agents run on.
 * Never the display name, which anyone can set. No match, or two, is no chat (the caller copies the draft instead).
 */
export function ownerChat<C extends { live: boolean; other: { userId: string }; directory?: { computers: readonly { computerId: string }[] } | null }>(
  contacts: readonly C[], owner: { userId?: string | null; computerId: string },
): C | null {
  const hits = contacts.filter((c) => c.live && ((owner.userId && c.other.userId === owner.userId) || c.directory?.computers.some((m) => m.computerId === owner.computerId)))
  return hits.length === 1 ? hits[0]! : null
}
