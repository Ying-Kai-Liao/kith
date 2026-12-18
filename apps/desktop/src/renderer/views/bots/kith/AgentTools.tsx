import { useEffect, useMemo, useRef, useState } from 'react'
import { useStore } from '../../../store/context'
import type { KithConnector, KithTools } from '@shared/kith-tools'
import type { HostClient } from '../../../client/host-client'
import { AgentToolsView, connectorKey, skillKey, type Section } from './AgentToolsView'
import { AddConnectionSheet } from './AddConnectionSheet'
import { connectConnector } from './connect-connector'
import { ComposioConnectSheet, ComposioKeySheet } from '../../marketplace/ComposioViews'
import { InstallConnectorSheet } from '../../marketplace/ConnectorSheets'
import { errorText, market, type ComposioStatus, type InstalledConnector, type MarketConnector } from '../../marketplace/market-models'
import { FormSheet } from '../../marketplace/pieces'

/** The sheet the page has open on top of itself, if any. */
type Sheet =
  | { kind: 'add' }
  | { kind: 'composio-key'; status: ComposioStatus }
  | { kind: 'composio-fields'; connector: KithConnector; slug: string }
  | { kind: 'key'; item: MarketConnector }

/**
 * The connections and skills a kith agent holds, as `kith <agent> connectors|skills --json` says. A connection can be
 * connected, signed in again or removed here; adding a new one picks from what is installed (Extensions installs more).
 * Read again on every change and on refocus, never patched locally.
 */
export function AgentTools({ botId }: { botId: string }) {
  const store = useStore()
  const agentName = store.bots.get(botId)?.name ?? 'This agent'
  const [tools, setTools] = useState<KithTools | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [connecting, setConnecting] = useState<string | null>(null)
  const [failedConnect, setFailedConnect] = useState<string | null>(null)
  const [expanded, setExpanded] = useState<ReadonlySet<Section>>(new Set())
  const [sheet, setSheet] = useState<Sheet | null>(null)
  // What is installed on this Mac, for titles and logos, and for the registry name Add key opens its form by.
  const [installed, setInstalled] = useState<Map<string, InstalledConnector>>(new Map())
  // The newest read wins: a slow answer for the agent shown before must not replace this one's.
  const reads = useRef(0)
  // One sign-in at a time; a ref, because a second tap lands before the state has re-rendered.
  const signing = useRef<{ cancelled: boolean } | null>(null)

  const load = async () => {
    const mine = ++reads.current
    try {
      const client = await store.ready()
      const got = await client.kithTools(botId)
      if (mine !== reads.current) return
      setTools(got)
      setError(null)
      void market.connectors(client).then((list) => {
        if (mine === reads.current) setInstalled(new Map(list.map((i) => [i.id, i])))
      }, () => {})
    } catch (e) {
      if (mine !== reads.current) return
      // The page says "couldn't load"; why goes to the log.
      console.warn(`kithTools ${botId}:`, e)
      setError(errorText(e))
    }
  }
  useEffect(() => {
    setTools(null)
    setError(null)
    setConfirming(null)
    setConnecting(null)
    setFailedConnect(null)
    setExpanded(new Set())
    void load()
    // Extensions changes (an install, a sign-in elsewhere) show here when the window is back in front.
    const onFocus = () => { if (!signing.current) void load() }
    window.addEventListener('focus', onFocus)
    return () => {
      reads.current++
      window.removeEventListener('focus', onFocus)
      if (signing.current) signing.current.cancelled = true
    }
  }, [botId])

  const remove = async (key: string, op: (c: HostClient) => Promise<unknown>) => {
    if (busy) return
    setConfirming(null)
    setBusy(key)
    setError(null)
    let why: string | null = null
    try {
      await op(await store.ready())
    } catch (e) {
      why = errorText(e)
    }
    // Read again either way; a successful read clears the error, so the failed Remove's reason goes back after it.
    await load()
    if (why) setError(why)
    setBusy(null)
  }

  const connect = async (c: KithConnector) => {
    if (signing.current) return
    const token = { cancelled: false }
    signing.current = token
    setConnecting(connectorKey(c))
    setFailedConnect(null)
    try {
      const out = await connectConnector(store, botId, c, token)
      if (out.kind === 'composio-key') setSheet({ kind: 'composio-key', status: out.status })
      else if (out.kind === 'fields') setSheet({ kind: 'composio-fields', connector: c, slug: out.slug })
    } catch (e) {
      console.warn(`connect ${c.name}:`, e)
      if (!token.cancelled) setFailedConnect(connectorKey(c))
    }
    signing.current = null
    setConnecting(null)
    await load()
  }

  const addKey = async (c: KithConnector) => {
    const name = installed.get(c.name)?.registryName
    if (!name) return
    try {
      const { items } = await market.marketConnectors(await store.ready(), name)
      const item = items.find((i) => i.name === name)
      if (!item) throw new Error(`${name} is not listed`)
      setSheet({ kind: 'key', item })
    } catch (e) {
      console.warn(`add key ${c.name}:`, e)
      setFailedConnect(connectorKey(c))
    }
  }

  const has = useMemo(() => new Set((tools?.connectors ?? []).map((c) => c.name)), [tools])
  const closeSheet = () => setSheet(null)
  return (
    <>
      <AgentToolsView
        agentName={agentName}
        tools={tools}
        error={error}
        busy={busy}
        confirming={confirming}
        connecting={connecting}
        failedConnect={failedConnect}
        expanded={expanded}
        installed={installed}
        retry={() => { setError(null); void load() }}
        ask={setConfirming}
        cancel={() => setConfirming(null)}
        removeConnector={(c) => void remove(connectorKey(c), (client) => client.kithDisconnect(botId, c.name))}
        removeSkill={(s) => void remove(skillKey(s), (client) => client.kithSkillRemove(botId, s.name))}
        connect={(c) => void connect(c)}
        cancelConnect={() => { if (signing.current) signing.current.cancelled = true }}
        addKey={(c) => void addKey(c)}
        addConnection={() => setSheet({ kind: 'add' })}
        expand={(s) => setExpanded((was) => new Set(was).add(s))}
      />
      <FormSheet open={sheet?.kind === 'add'} onClose={closeSheet}>
        {sheet?.kind === 'add' ? <AddConnectionSheet botId={botId} agentName={agentName} has={has} added={() => void load()} /> : null}
      </FormSheet>
      <FormSheet open={sheet?.kind === 'composio-key'} onClose={closeSheet}>
        {sheet?.kind === 'composio-key' ? <ComposioKeySheet status={sheet.status} done={() => void load()} /> : null}
      </FormSheet>
      <FormSheet open={sheet?.kind === 'composio-fields'} onClose={closeSheet}>
        {sheet?.kind === 'composio-fields' ? (
          <ComposioConnectSheet
            key={sheet.slug}
            app={{ slug: sheet.slug, name: sheet.connector.name }}
            picker={false}
            agentName={agentName}
            done={() => {
              const c = sheet.connector
              void (async () => {
                try {
                  if (c.status === 'not granted') await (await store.ready()).kithConnect(botId, c.name)
                } catch (e) {
                  console.warn(`connect ${c.name}:`, e)
                }
                await load()
              })()
            }}
          />
        ) : null}
      </FormSheet>
      <FormSheet open={sheet?.kind === 'key'} onClose={closeSheet}>
        {sheet?.kind === 'key' ? <InstallConnectorSheet key={sheet.item.name} item={sheet.item} done={() => void load()} /> : null}
      </FormSheet>
    </>
  )
}
