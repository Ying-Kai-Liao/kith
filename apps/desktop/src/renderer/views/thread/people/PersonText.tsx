import type { Entry } from '@shared/models'
import { useStore } from '../../../store/context'
import { bodyParts, quotedEntry, splitQuote } from '../../../lib/message-text'
import { personName } from '@shared/person-name'
import { usePersonNames } from './use-person-names'
import { useGroupPeople } from './people-chat'
import { WebLink } from '../Links'
import './people-chat.css'

/** What a person typed, as typed, with a reply's quote as a block and the group's people marked where they are @'d. */
export function PersonText({ entry }: { entry: Entry }) {
  const store = useStore()
  const bot = store.bots.get(entry.botId)
  const { people } = useGroupPeople(bot)
  // Agents are @'d in the same type; only a person can be "you".
  const agents = store.myRooms.get(entry.botId)?.agents ?? (bot ? store.members(bot).map((a) => a.name) : [])
  const names = usePersonNames(entry.botId)
  const { quote, body } = splitQuote(entry.data.text ?? '')
  const source = quote ? quotedEntry(store.allEntries(entry.botId), entry, quote) : undefined
  const sender = source?.data.sender
  const writer = !source ? null
    : source.kind === 'agent' ? store.authorName(source.data.author ?? source.botId)
    : sender?.person ? personName(sender.person, sender.name, names)
    : null
  return (
    <>
      {quote ? (
        <span className="reply-block">
          <span>
            {writer ? <b>{writer}</b> : null}
            <span className="reply-block-text">{quote}</span>
          </span>
        </span>
      ) : null}
      {bodyParts(body, [...people, ...agents.map((name) => ({ name, you: false }))]).map((p, i) => (p.href ? <WebLink key={i} href={p.href}>{p.text}</WebLink> : p.mention ? <span key={i} className={`person-at ${p.mention}`}>{p.text}</span> : p.text))}
    </>
  )
}
