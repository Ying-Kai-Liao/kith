import { useContext, useEffect } from 'react'
import { useModels } from '../lib/observable'
import { AppContext } from '../store/context'
import { peopleFor } from '../store/people-store'

/**
 * The seed of a contact's drawn face: the person's `key` when a computer this account owns lists one for them, so the
 * face is the one their groups show; else the account id. A one-to-one chat has no photo (hosts serve them per room).
 */
export function useContactSeed(): (userId: string) => string {
  const app = useContext(AppContext)
  const owned = [...(app?.stores.values() ?? [])].filter((s) => s.isOwner)
  const lists = owned.map(peopleFor)
  useModels(lists)
  const online = owned.filter((s) => s.connection.kind === 'online').length
  useEffect(() => {
    for (const list of lists) if (list.supported === null) void list.load()
  }, [lists.length, online])
  return (userId) => lists.flatMap((l) => l.people).find((p) => p.userId === userId && p.key)?.key ?? userId
}
