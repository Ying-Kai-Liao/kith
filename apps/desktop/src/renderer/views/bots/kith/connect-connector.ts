import type { BotStore } from '../../../store/bot-store'
import type { KithConnector } from '@shared/kith-tools'
import { composioSlug } from '../../marketplace/composio-models'
import { market, needsSignIn, sleep, type ComposioStatus } from '../../marketplace/market-models'
import { pluginsFor } from '../../marketplace/plugins'

/** What a Connect or Reconnect from the agent page ended in; `fields` and `composio-key` need a sheet the page opens. */
export type ConnectOutcome =
  | { kind: 'done' }
  | { kind: 'cancelled' }
  | { kind: 'fields'; slug: string }
  | { kind: 'composio-key'; status: ComposioStatus }

const FINISHED_BADLY = new Set(['failed', 'expired', 'inactive'])

/**
 * Connects (or signs in again) one connector row, with the calls the Extensions page makes: a Composio app goes
 * through Composio's sign-in page and is polled until active; any other connector signs in through the plugins
 * model. A row the agent was not granted is then granted to it (`kith <agent> connect`). `token.cancelled` ends the
 * wait quietly; a failure throws.
 */
export async function connectConnector(store: BotStore, botId: string, c: KithConnector, token: { cancelled: boolean }): Promise<ConnectOutcome> {
  const client = await store.ready()
  const grant = async (): Promise<ConnectOutcome> => {
    if (c.status === 'not granted') await client.kithConnect(botId, c.name)
    return { kind: 'done' }
  }
  const slug = composioSlug(c.name)
  if (slug) {
    const status = await market.composioStatus(client)
    if (!status.configured) return { kind: 'composio-key', status }
    const plan = await market.composioConnect(client, slug)
    if (plan.status === 'needsFields') return { kind: 'fields', slug }
    if (plan.status === 'redirect' && plan.connection) {
      if (plan.url && URL.canParse(plan.url)) window.kith.app.openExternal(plan.url)
      // Up to 10 minutes, like the Extensions sheet; a few failed reads in a row are a flaky network.
      let misses = 0
      for (let i = 0; ; i++) {
        if (i >= 300) throw new Error('Timed out waiting for the sign-in.')
        await sleep(2000)
        if (token.cancelled) return { kind: 'cancelled' }
        try {
          const state = await market.composioConnection(client, plan.connection)
          misses = 0
          if (state.status === 'active') break
          if (FINISHED_BADLY.has(state.status)) throw new Error(`Composio says the sign-in ${state.status}.`)
        } catch (e) {
          if (++misses >= 3 || (e instanceof Error && e.message.startsWith('Composio says'))) throw e
        }
      }
    }
    return token.cancelled ? { kind: 'cancelled' } : grant()
  }
  const installed = (await market.connectors(client)).find((i) => i.id === c.name)
  if (installed && needsSignIn(installed)) {
    await pluginsFor(store).signIn(c.name)
    if (token.cancelled) return { kind: 'cancelled' }
    // signIn returns quietly when the person closes the browser; still signed out means nothing changed.
    const again = (await market.connectors(client)).find((i) => i.id === c.name)
    if (again && needsSignIn(again)) return { kind: 'cancelled' }
  } else if (!installed && c.status !== 'not granted') {
    throw new Error(`${c.name} is not installed on this Mac.`)
  }
  return grant()
}
