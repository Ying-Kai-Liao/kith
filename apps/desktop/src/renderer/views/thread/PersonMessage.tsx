import { useState, type ReactNode } from 'react'
import type { Entry } from '@shared/models'
import { personName } from '@shared/person-name'
import { AnchoredMenu, useContextMenu, type MenuItem, type ReactionPick } from '../../components/Overlay'
import { useStore } from '../../store/context'
import { AttachmentList } from './Attachments'
import { linkAt, linkItems } from './Links'
import { relativeTime } from './chat-items'
import { GroupRow } from './people/GroupRow'
import { useGroupPeople } from './people/people-chat'
import { PersonText } from './people/PersonText'
import { FaceButton } from './people/ProfileCard'
import { usePersonNames } from './people/use-person-names'
import './person-message.css'

export { usePersonNames }

const fullDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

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
  const store = useStore()
  const name = personName(person, entry.data.sender?.name, usePersonNames(entry.botId))
  const { faces, people } = useGroupPeople(store.bots.get(entry.botId))
  const ref = faces.face(entry.botId, person, entry.data.sender?.sky)
  const role = people.find((p) => p.person === person)?.role ?? (person === null ? 'Owner' : store.myRooms.has(entry.botId) ? 'Invited' : 'Invited by you')
  const menu = useContextMenu()
  // The link the menu was opened on: it gets Copy link and Open link on top.
  const [link, setLink] = useState<string | null>(null)
  const openMenu = (e: React.MouseEvent) => {
    const at = linkAt(e)
    if (!items && !at) return
    setLink(at)
    menu.onContextMenu(e)
  }
  return (
    <GroupRow
      className={className}
      name={head ? name : null}
      time={relativeTime.time(entry.createdAt)}
      after={after}
      face={head ? <FaceButton face={{ seed: ref.seed, sky: ref.sky, name, src: faces.photo(entry.botId, ref) }} name={name} role={role} size={36} /> : null}
    >
      <div className="person-message" title={fullDate.format(entry.createdAt)} onContextMenu={openMenu}>
        {/* What a person typed, as typed: no markdown to swallow its line breaks. */}
        {entry.data.text ? <div className="bubble person selectable"><PersonText entry={entry} /></div> : null}
        {entry.data.attachments?.length ? <AttachmentList attachments={entry.data.attachments} botId={entry.botId} leading /> : null}
      </div>
      {items || link ? <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={() => [...linkItems(link), ...(items?.() ?? [])]} reactions={reactions} /> : null}
      {children}
    </GroupRow>
  )
}
