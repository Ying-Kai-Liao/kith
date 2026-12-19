import type { ConnectorInfo, Holders } from '@shared/keys-rows'
import type { KeyRow } from '@shared/secret-card'
import type { HostClient } from '../client/host-client'
import { Observable } from '../lib/observable'

const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/**
 * Settings → Keys and accounts on one computer (the twin of iOS KeysStore): the kith-auth keys, the installed
 * connectors that have keys, who holds each, and whether 1Password is connected. Only names, agents and dates arrive;
 * there is no value to show. Changes go one at a time per row (`busy`), and the lists are read again after, never
 * patched, so a double click sends nothing twice.
 */
export class KeysStore extends Observable {
  keys: KeyRow[] = []
  connectors: ConnectorInfo[] = []
  /** Which agents hold each connector; null until read, and a failed read keeps the last one. */
  available: Holders[] | null = null
  /** Whether 1Password is connected; null until read. */
  onePassword: boolean | null = null
  loaded = false
  /** Why the keys could not be read. */
  error: string | null = null
  /** Why the last change failed. */
  changeError: string | null = null
  /** "<profile>/<agent>" (a removal), "<id>/<agent>" (a disconnect), "<id>:<key>" (a delete), "<id>:remove" (a connector removal) in flight. */
  busy = new Set<string>()
  private request = 0

  constructor(private readonly client: () => Promise<HostClient>) { super() }

  async load(): Promise<void> {
    const request = ++this.request
    let client: HostClient
    try {
      client = await this.client()
      const keys = await client.listKeys()
      if (request !== this.request) return
      this.keys = keys
      this.error = null
    } catch (error) {
      if (request !== this.request) return
      // The list from before stays; the page says why it may be old.
      this.error = message(error)
      this.loaded = true
      this.changed()
      return
    }
    // The rest is optional: an older host lacks some of it.
    const [connectors, available, status] = await Promise.allSettled([
      client.call<{ items: ConnectorInfo[] }>('connectors'),
      client.kithConnectorsAvailable(),
      client.call<{ onePasswordConnected: boolean }>('credentialStatus', {}, 60_000),
    ])
    if (request !== this.request) return
    if (connectors.status === 'fulfilled') this.connectors = connectors.value.items
    if (available.status === 'fulfilled') this.available = available.value
    if (status.status === 'fulfilled') this.onePassword = status.value.onePasswordConnected
    this.loaded = true
    this.changed()
  }

  /** Runs one change unless the same one is already on its way; then reads again. */
  private async change(token: string, run: (client: HostClient) => Promise<unknown>): Promise<void> {
    if (this.busy.has(token)) return
    this.busy.add(token)
    this.changeError = null
    this.changed()
    try {
      await run(await this.client())
      await this.load()
    } catch (error) {
      this.changeError = message(error)
    } finally {
      this.busy.delete(token)
      this.changed()
    }
  }

  fail(text: string) {
    this.changeError = text
    this.changed()
  }

  /** Takes an agent off a kith-auth key; the key stays saved. */
  remove(agent: string, key: KeyRow) {
    return this.change(`${key.profile}/${agent}`, (c) => c.revokeKey(agent, key.service, key.profile))
  }

  /** Takes the connector off one agent (`kithDisconnect`). */
  disconnect(botId: string, agent: string, connector: string) {
    return this.change(`${connector}/${agent}`, (c) => c.kithDisconnect(botId, connector))
  }

  /** Removes the connector from this computer: its keys or sign-in and every agent's hold on it (`removeConnector`). */
  removeConnector(connector: string) {
    return this.change(`${connector}:remove`, (c) => c.call('removeConnector', { id: connector }))
  }

  /** Forgets this computer's sign-in of an OAuth connector and keeps it installed (`connectorSignOut`). */
  signOut(connector: string) {
    return this.change(`${connector}:signout`, (c) => c.call('connectorSignOut', { id: connector }))
  }

  /** Clears one key of a connector: `credentialUpdateConnector` with an empty value. The value was never here. */
  clear(connector: string, key: string) {
    return this.change(`${connector}:${key}`, (c) => c.call('credentialUpdateConnector', { id: connector, fields: { [key]: '' } }, 120_000))
  }
}
