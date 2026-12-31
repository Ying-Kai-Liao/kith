import { useEffect, useSyncExternalStore } from 'react'
import { lookupPerson, type PersonNames } from '@shared/person-name'
import { ownerNameOf } from '@shared/room-people'
import { useStoreRef } from '../../../store/context'
import { peopleFor } from '../../../store/people-store'

/** Stores with a read in flight, so a chat of many rows asks the host once. */
const asking = new WeakSet<object>()

/** The names this window has for a room's people: an invited person's from their rooms' members, the owner's from People. */
export function usePersonNames(botId: string): PersonNames {
  const store = useStoreRef()
  const model = peopleFor(store)
  // Every person row asks: re-render when a list is read again, not on the model's busy, limit or audit changes.
  const people = useSyncExternalStore(model.subscribe, () => model.people)
  const rooms = useSyncExternalStore(store.subscribe, () => store.myRooms)
  // The owner's list is what names an old or cached line, so it is read as soon as a person shows.
  useEffect(() => {
    if (!store.isOwner || model.supported !== null || asking.has(store)) return
    asking.add(store)
    void model.load().finally(() => asking.delete(store))
  }, [model, store])
  return { known: (id) => lookupPerson(rooms.values(), people, id), owner: ownerNameOf(store.myRooms.get(botId)) }
}
