import { useState } from 'react'
import type { Bot, Entry } from '@shared/models'
import { hiddenFromNames, hiddenMarkerHelp, hiddenMarkerText, isFirstJoin, joinLines, waitingAgent } from '@shared/room-people'
import { Button } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { BotAvatar } from '../../components/Avatar'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useModel } from '../../lib/observable'
import { roomPeopleFor } from '../../store/room-people-store'
import { answeredBy } from './person-post'
import { useRoomFacts } from './room-facts'
import { personName } from '@shared/person-name'
import { usePersonNames } from './PersonMessage'
import { PersonFace } from '../../components/kith/PersonFace'
import { useGroupFaces } from './people/people-chat'
import './people/people-chat.css'
import './room-people.css'

/** "Ben joined · sees messages from here" (the first join adds the rule-6 line), "Ben left": centred, with the person's face. */
export function PersonLine({ entry }: { entry: Entry }) {
  const store = useStore()
  const names = usePersonNames(entry.botId)
  const faces = useGroupFaces(store, store.bots.get(entry.botId))
  const said = entry.data.person
  // An invited person reads the same lines without the owner's note about when agents answer.
  const member = store.myRooms.has(entry.botId)
  const id = said && typeof said === 'object' ? (said.id ?? null) : null
  const name = id && said && typeof said === 'object' ? personName(id, said.name, names) : null
  const lines = joinLines(entry, !member && isFirstJoin(store.allEntries(entry.botId), entry), (i, sent) => personName(i, sent, names))
  const ref = id ? faces.face(entry.botId, id, said && typeof said === 'object' ? said.sky : undefined) : null
  const bold = name && lines[0]!.startsWith(name) ? name : null
  return (
    <div className="person-line">
      <div className="person-line-main">
        {ref ? <PersonFace seed={ref.seed} sky={ref.sky} name={name} src={faces.photo(entry.botId, ref)} size={20} /> : null}
        <span>{bold ? <b>{bold}</b> : null}{bold ? lines[0]!.slice(bold.length) : lines[0]}</span>
      </div>
      {lines[1] ? <div>{lines[1]}</div> : null}
    </div>
  )
}

/** "From before Ben joined" under a message Ben can't see, only below his join line (the divider explains the rest). */
export function HiddenMarker({ entry }: { entry: Entry }) {
  const store = useStore()
  const stays = useModel(roomPeopleFor(store, entry.botId)).stays
  const people = usePersonNames(entry.botId)
  const [help, setHelp] = useState(false)
  const names = hiddenFromNames(entry, stays, (id) => personName(id, undefined, people))
  if (!names.length) return null
  const agent = entry.kind === 'agent' ? store.authorName(entry.data.author ?? null) : null
  return (
    <div>
      <button className="room-hidden-marker press" aria-label={`${names.join(' and ')} can't see this message.`} onClick={() => setHelp((v) => !v)}>
        <Icon name="eye.slash" size={11} color="var(--secondary)" />
        {hiddenMarkerText(names)}
      </button>
      {help ? <Text as="div" size="caption" tone="secondary">{hiddenMarkerHelp(names, agent)}</Text> : null}
    </div>
  )
}

/** A room turn that didn't answer: one quiet line, and Send again for the viewer's own message (back in the box, not sent). */
export function UnansweredLine({ entry }: { entry: Entry }) {
  const store = useStore()
  const list = store.allEntries(entry.botId)
  const at = list.findIndex((e) => e.id === entry.id)
  const own = answeredBy(list.slice(0, Math.max(at, 0)), store.myRooms.has(entry.botId))
  const agent = store.bots.get(entry.data.author ?? '')
  return (
    <HStack gap={8} className="room-unanswered chat-row">
      {agent ? <BotAvatar bot={agent} size={18} animated={false} /> : null}
      <Text size="footnote" tone="secondary" className="selectable">{entry.data.text}</Text>
      {own ? <Button kind="secondary" onClick={() => store.composerDrafts.set(entry.botId, null, own.data.text ?? '')}>Send again</Button> : null}
    </HStack>
  )
}

/** The 1:1 mounts a moment after the selection changes: look for the card's row for about a second, then bring it into view. */
function scrollToCard(id: string) {
  let tries = 0
  const look = () => {
    const row = document.querySelector(`[data-item="${CSS.escape(id)}"]`)
    if (row) row.scrollIntoView({ block: 'center' })
    else if (++tries < 20) setTimeout(look, 50)
  }
  look()
}

/** PR C's waiting notice, as a pointer into Kai's 1:1 with the agent (the card counts there, once). Kai only. */
export function WaitingPointer({ entry, agent }: { entry: Entry; agent: string }) {
  const store = useStore()
  const bot = [...store.bots.values()].find((b) => b.kind !== 'group' && (b.name === agent || b.hqAgent === agent))
  const card = bot ? store.allEntries(bot.id).find((e) => e.kind === 'permission' && e.data.room === entry.botId && e.data.status === 'pending') : undefined
  // Answered or closed: the row turns muted. Nothing open and no card found reads the same.
  const open = !!card
  return (
    <HStack gap={8} className="room-pointer chat-row">
      {bot ? <BotAvatar bot={bot} size={18} animated={false} /> : null}
      {open ? (
        <>
          <Text size="footnote" tone="text">{agent} is waiting for you</Text>
          <button className="press" onClick={() => { if (!bot) return; store.setSelection(bot.id); if (card) scrollToCard(card.id) }}>Open <Icon name="chevron.right" size={10} color="var(--secondary)" /></button>
        </>
      ) : (
        <Text size="footnote" tone="secondary">{agent} · you answered</Text>
      )}
    </HStack>
  )
}

/** The notice line a room's entry becomes: a join divider, the waiting pointer, else nothing special (null). */
export function roomNoticeFor(entry: Entry, chat: Bot | null, isOwner: boolean) {
  if (entry.data.notice === 'personJoined' || entry.data.notice === 'personLeft') return <PersonLine entry={entry} />
  const agent = isOwner && chat ? waitingAgent(entry) : null
  return agent ? <WaitingPointer entry={entry} agent={agent} /> : null
}

/** In the 1:1: where a room turn's card came from. Tap goes to the room. */
export function CardOrigin({ entry }: { entry: Entry }) {
  const store = useStore()
  const room = entry.data.room ? store.bots.get(entry.data.room) : undefined
  if (!room) return null
  return (
    <button className="room-origin press" onClick={() => store.setSelection(room.id)}>
      <Icon name="bubble.left.and.bubble.right" size={11} color="var(--secondary)" />
      From {room.name} · runs for everyone in {room.name}
    </button>
  )
}

/** Above Kai's box: which agents won't answer in this room, and why (a state, not a question; Fix opens Room info). */
export function WontAnswerLine({ group, fix }: { group: Bot; fix: () => void }) {
  const f = useRoomFacts(group)
  if (!f.enabled || !f.wont) return null
  return (
    <div className="room-wont" role="status">
      <Icon name="person.crop.circle.badge.xmark" size={16} color="var(--secondary)" />
      <Text size="footnote" tone="text">{f.wont.line}</Text>
      <button className="room-wont-fix press" onClick={fix}>Fix</button>
    </div>
  )
}
