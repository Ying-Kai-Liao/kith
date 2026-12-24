import { useEffect, useState } from 'react'
import { accessHidden } from '@shared/kith-access'
import type { AccessGrant } from '@shared/kith-info'
import type { AgentPeople } from '@shared/usage-limits'
import { useStore, useStoreRef } from '../../../store/context'
import { peopleFor } from '../../../store/people-store'
import { useModel } from '../../../lib/observable'

const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/**
 * What People and Websites both draw from: the agent's ledger, its people's budgets and the names the app knows them by.
 * One read, so a row added or removed moves in both. Key the caller by agent: nothing here resets for another one.
 */
export function useAccessLedger(agent: string) {
  const host = useStoreRef()
  const store = useStore()
  const known = peopleFor(store)
  useModel(known)
  const [grants, setGrants] = useState<AccessGrant[] | null>(null)
  const [hidden, setHidden] = useState(false)
  const [people, setPeople] = useState<AgentPeople | null>(null)
  /** `agentPeople` has answered or failed: until then nobody can say "only you". */
  const [peopleRead, setPeopleRead] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    if (!store.isOwner) return
    let live = true
    host.ready().then((c) => c.accessLedger({ agent })).then((g) => live && setGrants(g)).catch((e: unknown) => {
      if (!live) return
      if (accessHidden(e)) setHidden(true)
      else setError(message(e))
    })
    // The budgets are a bonus: without them the list stands.
    host.ready().then((c) => c.agentPeople(agent)).then((p) => live && setPeople(p)).catch(() => {}).finally(() => live && setPeopleRead(true))
    void known.load()
    return () => { live = false }
  }, [host, agent])
  return {
    hidden: hidden || !store.isOwner,
    grants,
    people,
    peopleRead,
    names: known.people,
    error,
    /** Takes a row away on the host, then off the list; a failure throws and leaves it. */
    remove: async (g: AccessGrant) => {
      await (await host.ready()).removeGrant(g)
      setGrants((now) => (now ?? []).filter((x) => x.key !== g.key))
    },
    /** Adds a website for the agent's guests and shows its row, reading the ledger again if the host sent none. */
    addSite: async (site: string) => {
      const client = await host.ready()
      const added = await client.addGuestSite(agent, site)
      if (added) setGrants((now) => [...(now ?? []).filter((x) => x.key !== added.key), added])
      else await client.accessLedger({ agent }).then(setGrants, () => {})
    },
  }
}

export type AccessLedger = ReturnType<typeof useAccessLedger>
