import { useEffect, useSyncExternalStore, type ReactNode } from 'react'
import type { Entry } from '@shared/models'
import { lookupPerson, personName, type PersonNames } from '@shared/person-name'
import { ownerNameOf } from '@shared/room-people'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { AnchoredMenu, useContextMenu, type MenuItem, type ReactionPick } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { useStoreRef } from '../../store/context'
import { peopleFor } from '../../store/people-store'
import { AttachmentList } from './Attachments'
import './person-message.css'

const fullDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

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

/** Another person's message: face and name, their words in a bubble on the left, then what they sent with it. */
export function PersonMessage({ entry, person, head, className, after, items, reactions, children }: {
  entry: Entry
  person: string | null
  /** False inside a run of the same person's messages: face and name show once. */
  head: boolean
  className: string
  /** After the name, on the head line. */
  after?: ReactNode
  items?: () => MenuItem[]
  reactions?: ReactionPick
  children?: ReactNode
}) {
  const name = personName(person, entry.data.sender?.name, usePersonNames(entry.botId))
  const menu = useContextMenu()
  return (
    <VStack align="flex-start" gap={4} className={className}>
      {head ? (
        <HStack gap={8}>
          <SkyPatch id={person ?? 'owner'} size={24} />
          <span className="bot-name">{name}</span>
          {after}
        </HStack>
      ) : null}
      <div className="person-message" title={fullDate.format(entry.createdAt)} onContextMenu={items ? menu.onContextMenu : undefined}>
        {/* What a person typed, as typed: no markdown to swallow its line breaks. */}
        {entry.data.text ? <div className="bubble person selectable">{entry.data.text}</div> : null}
        {entry.data.attachments?.length ? <AttachmentList attachments={entry.data.attachments} botId={entry.botId} leading /> : null}
      </div>
      {items ? <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={items} reactions={reactions} /> : null}
      {children}
    </VStack>
  )
}
