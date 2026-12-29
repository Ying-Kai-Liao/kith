import { useEffect, useSyncExternalStore, type ReactNode } from 'react'
import type { Entry } from '@shared/models'
import { ownerNameOf } from '@shared/room-people'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { AnchoredMenu, useContextMenu, type MenuItem, type ReactionPick } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { useStoreRef } from '../../store/context'
import { peopleFor } from '../../store/people-store'
import { AttachmentList } from './Attachments'
import { personName, UNNAMED_PERSON, type PersonNames } from './person-post'
import './person-message.css'

const fullDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

/** The names this window has for a room's people. An invited person is told no ids, so they only get the owner's. */
export function usePersonNames(botId: string): PersonNames {
  const store = useStoreRef()
  const model = peopleFor(store)
  // Every person row asks: re-render when the list is read again, not on the model's busy, limit or audit changes.
  const people = useSyncExternalStore(model.subscribe, () => model.people)
  return { known: (id) => people.find((p) => p.personId === id)?.name, owner: ownerNameOf(store.myRooms.get(botId)) }
}

/** Stores with a read in flight, so a room of unnamed rows asks the host once. */
const asking = new WeakSet<object>()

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
  const store = useStoreRef()
  const name = personName(person, entry.data.sender?.name, usePersonNames(entry.botId))
  const menu = useContextMenu()
  // Only the owner can look a person up, and only a message without a usable name needs to.
  useEffect(() => {
    if (name !== UNNAMED_PERSON || !store.isOwner || peopleFor(store).supported !== null || asking.has(store)) return
    asking.add(store)
    void peopleFor(store).load().finally(() => asking.delete(store))
  }, [name, store])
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
