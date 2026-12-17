import { useEffect, useRef, useState } from 'react'
import { useStore } from '../../../store/context'
import type { KithTools } from '@shared/kith-tools'
import type { HostClient } from '../../../client/host-client'
import { AgentToolsView, connectorKey, skillKey } from './AgentToolsView'

/**
 * The connectors and skills a kith agent holds, as `kith <agent> connectors|skills --json` says, each with Remove.
 * Adding happens in the Marketplace, which asks which bot. Read again on every change, never patched locally.
 */
export function AgentTools({ botId }: { botId: string }) {
  const store = useStore()
  const [tools, setTools] = useState<KithTools | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  // The newest read wins: a slow answer for the agent shown before must not replace this one's.
  const reads = useRef(0)

  const load = async () => {
    const mine = ++reads.current
    try {
      const got = await (await store.ready()).kithTools(botId)
      if (mine !== reads.current) return
      setTools(got)
      setError(null)
    } catch (e) {
      if (mine !== reads.current) return
      // The page says "couldn't load"; why goes to the log.
      console.warn(`kithTools ${botId}:`, e)
      setError(e instanceof Error ? e.message : String(e))
    }
  }
  useEffect(() => {
    setTools(null)
    setError(null)
    setConfirming(null)
    void load()
    return () => {
      reads.current++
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
      why = e instanceof Error ? e.message : String(e)
    }
    // Read again either way; a successful read clears the error, so the failed Remove's reason goes back after it.
    await load()
    if (why) setError(why)
    setBusy(null)
  }

  return (
    <AgentToolsView
      tools={tools}
      error={error}
      busy={busy}
      confirming={confirming}
      retry={() => { setError(null); void load() }}
      ask={setConfirming}
      cancel={() => setConfirming(null)}
      removeConnector={(c) => void remove(connectorKey(c), (client) => client.kithDisconnect(botId, c.name))}
      removeSkill={(s) => void remove(skillKey(s), (client) => client.kithSkillRemove(botId, s.name))}
    />
  )
}
