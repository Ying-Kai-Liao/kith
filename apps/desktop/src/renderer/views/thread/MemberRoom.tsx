import { useEffect, useState } from 'react'
import type { Bot } from '@shared/models'
import { BEN_START_LINES, askedLine, ownerLine, ownerNameOf, roomAgentNames } from '@shared/room-people'
import { Button } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { ownerName } from '@shared/person-name'
import { useGroupPeople } from './people/people-chat'
import { PersonRow } from './people/PersonRow'
import { avatarImage } from '@shared/crew'
import { BotAvatar } from '../../components/kith'
import { roomAgentBots } from './people/room-agents'
import { MemberRoomNotifications } from './RoomNotifications'
import './room-people.css'

const POLL_MS = 8000

/**
 * An invited person's room (SPEC §8-§10): a group in their roster whose messages they read from when they were added.
 * The host pushes nothing to people here, so the open room is re-read every few seconds and on focus.
 */
export function useMemberRoom(botId: string) {
  const store = useStore()
  const inRoom = store.myRooms.has(botId)
  useEffect(() => {
    if (!inRoom) return
    // The list first: a new stay drops the old messages before the room is read again.
    const refresh = () => void store.refreshMyRooms().then(() => store.loadRoom(botId))
    refresh()
    const timer = setInterval(refresh, POLL_MS)
    const onFocus = refresh
    window.addEventListener('focus', onFocus)
    return () => {
      clearInterval(timer)
      window.removeEventListener('focus', onFocus)
    }
  }, [store, botId, inRoom])
  return inRoom
}

/** Room info for a person: the people and agents in the room, whose room it is, and Leave. */
export function MemberRoomInfo({ room }: { room: Bot }) {
  const store = useStore()
  const info = store.myRooms.get(room.id)
  const [leaving, setLeaving] = useState(false)
  const { faces, people } = useGroupPeople(room)
  return (
    <div className="room-people" style={{ padding: '0 20px' }}>
      {people.length ? <div className="details-members-head"><span className="people-section-title">People</span></div> : null}
      {people.map((p) => {
        const ref = faces.face(room.id, p.person)
        return <PersonRow key={p.person ?? 'owner'} face={{ seed: ref.seed, sky: ref.sky, name: p.name, src: faces.photo(room.id, ref) }} name={p.name} role={p.role} you={p.you} />
      })}
      <div className="details-members-head"><span className="people-section-title">Agents</span></div>
      {(info ? roomAgentBots(info) : []).map((agent) => { const name = agent.name; return (
        <div key={agent.id} className="person-row">
          <BotAvatar face={avatarImage(agent) ?? 'group'} color={agent.avatarColor} id={agent.id} size={36} animated={false} />
          <span className="person-row-text">
            <span className="person-row-name agent">{name}</span>
            <span className="person-row-role">{ownerName(info?.ownerName) ? `${ownerName(info?.ownerName)}'s agent · write @${name}` : `Answers when you write @${name}`}</span>
          </span>
        </div>
      )})}
      <Text as="div" size="footnote" tone="secondary" className="room-people-footer">
        {ownerLine(room.name, ownerNameOf(info))}
      </Text>
      <MemberRoomNotifications room={room} />
      <button className="press bot-member-remove room-leave" onClick={() => setLeaving(true)}>Leave {room.name}</button>
      <Dialog
        open={leaving}
        title={`Leave ${room.name}?`}
        message={`You stop seeing ${room.name}. ${ownerNameOf(info)[0]!.toUpperCase()}${ownerNameOf(info).slice(1)} can add you again.`}
        actions={[{ title: 'Leave', destructive: true, action: () => void store.leaveRoom(room.id) }]}
        onClose={() => setLeaving(false)}
      />
    </div>
  )
}

/** The one neutral state for a room that is gone: left on another device, removed, or closed (the app can't tell, and doesn't guess). */
export function RoomClosed({ name, back }: { name: string; back: () => void }) {
  return (
    <div className="room-closed">
      <Text size="body" tone="text">You're no longer in {name}.</Text>
      <Button kind="secondary" onClick={back}>Back</Button>
    </div>
  )
}

/** The two opening lines at the top of a person's history, once no older page is left. */
export function MemberStartLines({ room, owner }: { room: string; owner?: string }) {
  return (
    <div className="room-line room-line-muted" style={{ flexDirection: 'column', gap: 2, padding: '12px 0' }}>
      {BEN_START_LINES(room, owner).map((l) => <span key={l}>{l}</span>)}
    </div>
  )
}

/** "Asked planner" under the person's newest message that @'d an agent, until an agent reply lands. */
export function AskedLine({ botId }: { botId: string }) {
  const store = useStore()
  const info = store.myRooms.get(botId)
  const line = info ? askedLine(store.chat(botId), roomAgentNames(info)) : null
  return line ? <Text as="div" size="footnote" tone="secondary" className="room-line room-line-muted" style={{ justifyContent: 'flex-end' }}>{line}</Text> : null
}
