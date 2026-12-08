// Settings › Keys and accounts: the page's rows, from the host's key list, installed connectors and holders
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
  const known: Record<string, string> = { github: 'GitHub', gitlab: 'GitLab', openai: 'OpenAI', aws: 'AWS' }
  return known[service.toLowerCase()] ?? service.charAt(0).toUpperCase() + service.slice(1)
}

export function serviceSite(service: string): string | null {
  return ({ github: 'github.com', stripe: 'stripe.com', gitlab: 'gitlab.com', openai: 'openai.com' } as Record<string, string>)[service.toLowerCase()] ?? null
}

/** The agents' names, comma separated, or "Not in use". */
export const holdersLine = (agents: string[]) => (agents.length === 0 ? 'Not in use' : agents.join(', '))

/** Composio apps have no key of their own: Composio's key is the one row for them all. */
export const hasKeys = (c: ConnectorInfo) => c.kind !== 'composio' && keyList(c).length > 0
export const isSignedOut = (c: ConnectorInfo) => c.kind !== 'composio' && c.auth === 'signedOut'

/**
 * The Services rows: kith-auth services (one row however many accounts), then connectors that have keys or wait for
 * sign-in. Signed out ones come first, then by name. `display` turns an agent's id into the name the owner knows.
 */
export function keyRows(keys: KeyRow[], connectors: ConnectorInfo[], available: Holders[] | null, display: (agent: string) => string = (a) => a): KeyListRow[] {
  const services = keysByService(keys).map((group): KeyListRow => {
    const only = group.keys.length === 1 ? group.keys[0] : null
    return {
      id: `service:${group.service}`,
      kind: 'service',
      title: serviceName(group.service),
      subtitle: only ? holdersLine(only.agents.map(display)) : group.keys.map((k) => k.account).join(', '),
      site: serviceSite(group.service),
      registryName: null,
      signedOut: false,
    }
  })
  const apps = connectors.filter((c) => hasKeys(c) || isSignedOut(c)).map((c): KeyListRow => {
    const signedOut = isSignedOut(c)
    const who = available?.find((a) => a.name === c.id)?.connected
    return {
      id: `connector:${c.id}`,
      kind: 'connector',
      title: c.name,
      subtitle: signedOut ? 'Signed out' : !who ? 'Connector' : holdersLine(who.map(display)),
      site: null,
      registryName: c.registryName ?? null,
      signedOut,
    }
  })
  return [...services, ...apps].sort((a, b) => Number(b.signedOut) - Number(a.signedOut) || a.title.localeCompare(b.title))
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
