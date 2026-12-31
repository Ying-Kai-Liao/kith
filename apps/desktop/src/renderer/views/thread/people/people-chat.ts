// What a group view reads about its people: whether it has any, who the others are, and each one's face and role.
import { createContext, useContext, useEffect } from 'react'
import { isGroup, type Bot, type Entry } from '@shared/models'
import { calledName, ownerName, personName } from '@shared/person-name'
import { memberPeople, type GroupPerson } from './member-people'
import { useModel } from '../../../lib/observable'
import { useAccount } from '../../../store/account'
import { useStoreRef } from '../../../store/context'
import type { BotStore } from '../../../store/bot-store'
import { roomFacesFor } from '../../../store/room-faces'
import { usePersonNames } from './use-person-names'

export type { GroupPerson }
import { hasPeopleIn } from '../flat-chat'

/** Set by the transcript of a group with people in it: rows then take the face column. */
export const PeopleChat = createContext(false)
export const usePeopleChat = () => useContext(PeopleChat)

/** Re-renders on new photos and reads the group's people; `bot` null or not a group reads nothing. */
export function useGroupFaces(store: BotStore, bot: Bot | null | undefined) {
  const faces = useModel(roomFacesFor(store))
  const id = bot && isGroup(bot) ? bot.id : null
  const online = store.connection.kind === 'online'
  // A join or a leave writes a line, which moves the group's last time.
  useEffect(() => {
    if (id && !store.myRooms.has(id)) faces.load(id)
  }, [faces, store, id, online, bot?.lastAt])
  return faces
}

/** Everyone in the group, you first for the owner; `others` is what the group's picture and header show. */
export function useGroupPeople(bot: Bot | null | undefined) {
  const store = useStoreRef()
  const faces = useGroupFaces(store, bot)
  const names = usePersonNames(bot?.id ?? '')
  const account = useAccount()
  if (!bot || !isGroup(bot)) return { faces, people: [] as GroupPerson[], others: [] as GroupPerson[] }
  const room = store.myRooms.get(bot.id)
  const invited = 'Invited by you'
  let people: GroupPerson[]
  if (room) {
    people = memberPeople(room, names)
  } else {
    const seated = faces.seated(bot.id).map((id) => ({ person: id, name: personName(id, undefined, names), you: false, role: invited }))
    people = seated.length ? [{ person: null, name: ownerName(account.user?.name) ?? 'You', you: true, role: 'Owner' }, ...seated] : []
  }
  return { faces, people, others: people.filter((p) => !p.you) }
}

/** Whether rows of this group take the face column: it is, or has been, a group with people. */
export function usePeopleLayout(bot: Bot | null, entries: Entry[]) {
  const store = useStoreRef()
  const faces = useGroupFaces(store, bot)
  if (!bot || !isGroup(bot)) return false
  return store.myRooms.has(bot.id) || faces.seated(bot.id).length > 0 || hasPeopleIn(entries)
}

/** The first word of a name, for the header's list; a name with no space stays whole. */
export const firstName = (name: string) => (name === 'A guest' || name === 'The owner' ? calledName(name) : name.trim().split(/\s+/)[0]!)
