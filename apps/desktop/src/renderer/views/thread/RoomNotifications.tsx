// The Notifications switch of a group's info panel, above Leave. An invited person mutes the group for themselves; the
// owner's switch is the group's own `notify`.
import { useState } from 'react'
import type { Bot } from '@shared/models'
import { Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useStore } from '../../store/context'
import './room-notifications.css'

function NotificationsRow({ detail, on, onChange, error }: { detail: string; on: boolean; onChange: (on: boolean) => void; error?: string | null }) {
  return (
    <div className="room-notify">
      <Switch on={on} onChange={onChange} label="Notifications">
        <span className="room-notify-tile" aria-hidden><Icon name="bell" size={14} /></span>
        <span className="room-notify-text">
          <b>Notifications</b>
          <small>{detail}</small>
        </span>
      </Switch>
      {error ? <p className="room-notify-error" role="alert">{error}</p> : null}
    </div>
  )
}

/** Hidden on a host that can't mute (no `muted` on the room). */
export function MemberRoomNotifications({ room }: { room: Bot }) {
  const store = useStore()
  const muted = store.myRooms.get(room.id)?.muted
  const [error, setError] = useState<string | null>(null)
  if (muted == null) return null
  const change = async (on: boolean) => {
    setError(null)
    if (!(await store.muteRoom(room.id, !on))) setError(`Couldn't turn notifications ${on ? 'on' : 'off'}. Try again.`)
  }
  return <NotificationsRow detail={`New messages in ${room.name}`} on={!muted} onChange={(on) => void change(on)} error={error} />
}

/** Only on a host that tells people's messages apart: an older one sends none for them. A refusal is shown by `setNotify`. */
export function OwnerRoomNotifications({ group }: { group: Bot }) {
  const store = useStore()
  if (group.unreadPeople == null) return null
  return <NotificationsRow detail="New messages, answers and questions" on={group.notify ?? true} onChange={(on) => store.setNotify(group, on)} />
}
