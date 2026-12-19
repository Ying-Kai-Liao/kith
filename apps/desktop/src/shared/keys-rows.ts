// Settings › Keys and accounts: the page's rows, from the host's key list, installed connectors and holders
// (keys, sign-ins that wait, and sign-ins that are in place)
// (the desktop twin of iOS KeysStore). Names, agents and dates only; a key's value never reaches the renderer.

import { keysByService, type KeyRow } from './secret-card.ts'

/** One key of a connector: whether a value is saved and whether it is a 1Password reference. */
export interface ConnectorKey {
  name: string
  set: boolean
  op: boolean
}

/** The slice of an installed connector the page reads. */
export interface ConnectorInfo {
  id: string
  name: string
  kind: string
  registryName?: string | null
  /** Names of the keys that are set; an older host sends only these. */
  keys: string[]
  keyStatus?: { name: string; set: boolean; op: boolean }[] | null
  auth?: string | null
}

/** `kithConnectorsAvailable`: which agents hold each connector. */
export interface Holders {
  name: string
  connected: string[]
}

export interface KeyListRow {
  /** `service:<name>` or `connector:<id>`. */
  id: string
  kind: 'service' | 'connector'
  title: string
  subtitle: string
  /** The domain for the logo, when it isn't found from the name. */
  site: string | null
  registryName: string | null
  signedOut: boolean
}

/** The keys with their state; an older host only names the ones that are set. */
export const keyList = (c: ConnectorInfo): ConnectorKey[] => c.keyStatus ?? c.keys.map((name) => ({ name, set: true, op: false }))

/** A service's own spelling; plain capitalising gives "Github". */
export function serviceName(service: string): string {
  const known: Record<string, string> = { github: 'GitHub', gitlab: 'GitLab', openai: 'OpenAI', aws: 'AWS', onepassword: '1Password', openrouter: 'OpenRouter', deepseek: 'DeepSeek' }
  return known[service.toLowerCase()] ?? service.charAt(0).toUpperCase() + service.slice(1)
}

/** A service's own domain, for its logo (Google's favicon by domain). Same list as iOS KeysStore.serviceSite. */
const siteByService: Record<string, string> = {
  github: 'github.com', gitlab: 'gitlab.com', stripe: 'stripe.com', openai: 'openai.com', codex: 'openai.com',
  anthropic: 'anthropic.com', claude: 'anthropic.com', discord: 'discord.com', slack: 'slack.com', telegram: 'telegram.org',
  notion: 'notion.so', linear: 'linear.app', deepseek: 'deepseek.com', grok: 'x.ai', openrouter: 'openrouter.ai',
  onepassword: '1password.com', '1password': '1password.com',
}

/** The domain for a service or connector name, lowercased with spaces dropped; null when Kith does not know it. */
export function serviceSite(service: string): string | null {
  return siteByService[service.toLowerCase().replace(/ /g, '')] ?? null
}

/** The agents' names, comma separated, or "Not in use". */
export const holdersLine = (agents: string[]) => (agents.length === 0 ? 'Not in use' : agents.join(', '))

/** Composio apps have no key of their own: Composio's key is the one row for them all. */
export const hasKeys = (c: ConnectorInfo) => c.kind !== 'composio' && keyList(c).length > 0
export const isSignedOut = (c: ConnectorInfo) => c.kind !== 'composio' && c.auth === 'signedOut'
/** A sign-in (OAuth) connector that is signed in; with no keys it is only listed because of this. */
export const isSignedIn = (c: ConnectorInfo) => c.kind !== 'composio' && c.auth === 'signedIn'

/** `<how> · <who>`; just `<how>` when the holders could not be read. */
const withWho = (how: string, who: string[] | null | undefined, display: (agent: string) => string, none: string | null = 'Not in use') =>
  !who ? how : who.length === 0 ? (none === null ? how : `${how} · ${none}`) : `${how} · ${who.map(display).join(', ')}`

/**
 * The Services rows: kith-auth services (one row however many accounts), then connectors that have keys, wait for
 * sign-in or are signed in (a sign-in connector has no keys, so it would otherwise never show). Signed out ones come
 * first, then by name; on a name tie the sign-in row sits above the key row. The subtitle says how the agents get in
 * (`Key`, `Signed in`) and who holds it, so a Notion key and a Notion sign-in read differently. `display` turns an
 * agent's id into the name the owner knows.
 */
export function keyRows(keys: KeyRow[], connectors: ConnectorInfo[], available: Holders[] | null, display: (agent: string) => string = (a) => a): KeyListRow[] {
  const services = keysByService(keys).map((group): KeyListRow => {
    const only = group.keys.length === 1 ? group.keys[0] : null
    return {
      id: `service:${group.service}`,
      kind: 'service',
      title: serviceName(group.service),
      subtitle: only ? withWho('Key', only.agents, display) : `Keys · ${group.keys.map((k) => k.account).join(', ')}`,
      site: serviceSite(group.service),
      registryName: null,
      signedOut: false,
    }
  })
  const apps = connectors.filter((c) => hasKeys(c) || isSignedOut(c) || isSignedIn(c)).map((c) => {
    const signedOut = isSignedOut(c)
    const oauth = !hasKeys(c)
    const who = available?.find((a) => a.name === c.id)?.connected
    const keyNotSet = keyList(c).some((k) => !k.set)
    const row: KeyListRow = {
      id: `connector:${c.id}`,
      kind: 'connector',
      title: c.name,
      subtitle: signedOut ? withWho('Signed out', who, display, null)
        : oauth ? withWho('Signed in', who, display)
        : keyNotSet ? withWho('Key not set', who, display, null)
        : withWho('Key', who, display),
      site: serviceSite(c.name),
      registryName: c.registryName ?? null,
      signedOut,
    }
    return { row, oauth }
  })
  const all = [...services.map((row) => ({ row, oauth: false })), ...apps]
  return all
    .sort((a, b) => Number(b.row.signedOut) - Number(a.row.signedOut) || a.row.title.localeCompare(b.row.title) || Number(b.oauth) - Number(a.oauth))
    .map((x) => x.row)
}

/** How many connector keys are 1Password references. */
export const fromOnePassword = (connectors: ConnectorInfo[]) => connectors.reduce((n, c) => n + keyList(c).filter((k) => k.op).length, 0)

/** The connector keys that come from 1Password, one per key, for the 1Password pane. */
export const onePasswordKeys = (connectors: ConnectorInfo[]) =>
  connectors.flatMap((c) => keyList(c).filter((k) => k.op).map((k) => ({ id: `connector:${c.id}`, connector: c.name, key: k.name })))
    .sort((a, b) => a.connector.localeCompare(b.connector) || a.key.localeCompare(b.key))

/** The 1Password row's text; empty while unread. */
export function onePasswordLine(connected: boolean | null, fromIt: number): string {
  if (connected === null) return ''
  if (!connected) return 'Not connected'
  if (fromIt === 0) return 'Connected'
  return `Connected · ${fromIt} ${fromIt === 1 ? 'key comes' : 'keys come'} from it`
}

/** One key Kith keeps on this Mac: a name only, and the row of Services it selects. */
export interface KeychainKey {
  id: string
  title: string
  subtitle: string
  signedOut: boolean
}

/**
 * The keys kept in the Keychain: every kith-auth key (one per account) and every connector key that is set and not a
 * 1Password reference. Composio's key lives in the host's own vault, outside both lists, so it is not counted.
 */
export function keychainKeys(keys: KeyRow[], connectors: ConnectorInfo[]): KeychainKey[] {
  const own = keys.map((k): KeychainKey => ({ id: `service:${k.service}`, title: serviceName(k.service), subtitle: k.account, signedOut: false }))
  const apps = connectors.filter((c) => c.kind !== 'composio').flatMap((c) =>
    keyList(c).filter((k) => k.set && !k.op).map((k): KeychainKey => ({ id: `connector:${c.id}`, title: c.name, subtitle: k.name, signedOut: isSignedOut(c) })))
  return [...own, ...apps].sort((a, b) => Number(b.signedOut) - Number(a.signedOut) || a.title.localeCompare(b.title) || a.subtitle.localeCompare(b.subtitle))
}

/** The Keychain row's text; `count` is null when the keys could not be read, so it never claims "No keys yet". */
export function keychainLine(count: number | null): string {
  if (count === null) return 'On this Mac'
  if (count === 0) return 'On this Mac · No keys yet'
  return `On this Mac · ${count} ${count === 1 ? 'key' : 'keys'}`
}
