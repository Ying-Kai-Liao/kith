import { memo } from 'react'
import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { botGuestTag } from '@shared/bot-guest-chat'
import { groupCount } from '@shared/group-count'
import { folderName, isGroup, isWorking, needsInput, type Bot } from '@shared/models'
import { Icon } from '../components/Icon'
import { BotAvatar, BotGuestAvatar, CountBadge, OriginTag, SkyPatch } from '../components/kith'
import type { Face } from '../components/Avatar'
import { LiveBot } from '../components/Avatar'
import { messagePreview } from '../lib/message-preview'
import { rowLine } from '../lib/row-line'
import type { BotStore } from '../store/bot-store'
import { StoreContext } from '../store/context'
import { memberPreview, shortSender } from './crew/room-preview'
import { rowAlert } from './crew/row-alert'
import { rowTime } from './crew/row-time'
import { useGroupPeople } from './thread/people/people-chat'
import { PeopleGroupAvatar } from './thread/people/PeopleGroupAvatar'
import './crew/crew-sidebar.css'

const faceOf = (bot: Bot): Face => (isGroup(bot) ? 'group' : (avatarImage(bot) ?? DEFAULT_IMAGE))

/**
 * A Crew row (the mock's Mac density): the bot at 48 with no tile, its name, the time or state at the right, one
 * status line (ink when it needs you) and the ink count of what is new: questions waiting, and in a group people's
 * unread messages. In the rail only the bot at 36 shows.
 */
export const BotRow = memo(function BotRow(props: RowProps) {
  // The sidebar lists several computers: the row reads its own computer's people.
  return (
    <StoreContext.Provider value={props.store}>
      <Row {...props} />
    </StoreContext.Provider>
  )
})

interface RowProps {
  bot: Bot
  store: BotStore
  compact: boolean
  usingComputer: boolean
  members: Bot[]
  /** Questions waiting on you in this chat. */
  waiting: number
  /** Names the element that says the marks aloud, for a button whose own label hides its content. */
  describeId?: string
}

function Row({ bot, store, compact, usingComputer, members, waiting, describeId }: RowProps) {
  const { people, others } = useGroupPeople(bot)
  const working = isWorking(bot) && !needsInput(bot)
  const state = working ? 'working' : 'idle'
  const count = needsInput(bot) ? Math.max(1, waiting) : waiting
  if (compact) {
    return (
      <span className="cs-rail-face">
        <GuestBadged bot={bot} badge={14}><RowFace bot={bot} store={store} members={members} size={36} state={state} /></GuestBadged>
      </span>
    )
  }
  const group = isGroup(bot)
  const room = store.myRooms.get(bot.id)
  const alert = rowAlert({
    group,
    unread: bot.unread,
    unreadPeople: bot.unreadPeople,
    waiting: count,
    // The owner's switch is the group's `notify`; an invited person's is their own.
    muted: room ? room.muted === true : others.length > 0 && bot.notify === false,
  })
  // A group whose host tells people's messages apart shows the number after the time. Every other row, and every row of
  // an older host, keeps its layout: the dot before the time, a number in the time's place.
  const counts = group && bot.unreadPeople != null
  const dot = alert.dot ? <i className="cs-unread" role="img" aria-label="Unread" /> : null
  return (
    <span className="cs-row">
      <GuestBadged bot={bot} badge={16}><RowFace bot={bot} store={store} members={members} size={48} state={state} /></GuestBadged>
      <span className="cs-row-main">
        <span className="cs-row-top">
          {bot.pinned ? <Icon name="pin.fill" size={9} color="var(--kith-muted)" /> : null}
          <span className={`cs-row-name ${group ? 'group' : ''} ${alert.bold ? 'unread' : ''}`}>{bot.name}</span>
          {usingComputer ? <Icon name="cursorarrow.motionlines" size={10} color="var(--accent)" title="Using the computer" /> : null}
          <span className="cs-row-right" id={describeId} aria-label={describeId ? (alert.label ?? undefined) : undefined}>
            {counts ? null : dot}
            {counts || alert.count === 0 ? rightText(bot, store) : null}
            {alert.muted ? <span className="cs-row-muted" role="img" aria-label="notifications off"><Icon name="bell.slash" size={10} /></span> : null}
            {alert.count > 0 ? <CountBadge count={alert.count} muted={alert.muted} label={alert.label ?? undefined} /> : null}
            {counts ? dot : null}
          </span>
        </span>
        {bot.botGuest ? <span className="cs-row-status"><OriginTag origin="bot" label={botGuestTag(bot.botGuest)} /></span> : null}
        <span className={`cs-row-status ${count > 0 || bot.status === 'error' ? 'ink' : ''}`}>
          {statusLine(bot, store, others.map((p) => p.name), people.length)}
        </span>
      </span>
    </span>
  )
}

/**
 * A bot-guest chat keeps its agent's face (it is that agent's chat, and the tag below says who asks); the outside bot's
 * own picture sits on it as a small badge.
 */
function GuestBadged({ bot, badge, children }: { bot: Bot; badge: number; children: React.ReactNode }) {
  if (!bot.botGuest) return <>{children}</>
  return (
    <span className="cs-face-guest">
      {children}
      <span className="cs-face-guest-badge"><BotGuestAvatar provider={bot.botGuest.provider} size={badge} /></span>
    </span>
  )
}

interface RowFaceProps {
  bot: Bot
  members: Bot[]
  size: 36 | 48
  state: 'working' | 'idle'
}

/** A group with people in it shows them; otherwise the agents. */
function RowFace({ store, ...props }: RowFaceProps & { store: BotStore }) {
  const agents = <AgentsFace {...props} />
  return isGroup(props.bot) ? <PeopleGroupAvatar bot={props.bot} size={props.size} store={store} fallback={agents} /> : agents
}

function AgentsFace({ bot, members, size, state }: RowFaceProps) {
  if (isGroup(bot) && members.length >= 2) {
    const [a, b] = members
    return (
      <span className="cs-duo" style={{ width: size, height: size }} aria-hidden>
        <span className="cs-duo-a kc-bot-shadow"><LiveBot face={faceOf(a!)} color={a!.avatarColor} size={30} id={a!.id} animated={false} /></span>
        <span className="cs-duo-b kc-bot-shadow"><LiveBot face={faceOf(b!)} color={b!.avatarColor} size={30} id={b!.id} animated={false} /></span>
        <span className="cs-duo-sky"><SkyPatch id={bot.id} size={18} /></span>
      </span>
    )
  }
  return <BotAvatar face={faceOf(bot)} color={bot.avatarColor} id={bot.id} size={size} state={state} />
}

/** At the row's right: "working" while it is, the offline state of its computer, else the time of its last message. */
function rightText(bot: Bot, store: BotStore): string {
  if (isWorking(bot)) return 'working'
  if (store.isOffline) return 'offline'
  return rowTime(bot.lastAt)
}

/** The status line: what it needs, else its last message (also while it works), else who is in the group. */
function statusLine(bot: Bot, store: BotStore, others: string[], people: number): string {
  // Never the host's raw activity (a tool title or a shell command): the row's right side says "working" instead.
  if (needsInput(bot)) return 'Needs your approval'
  if (bot.status === 'error') return messagePreview(bot.lastMessage ?? 'Something went wrong')
  if (!isGroup(bot)) return messagePreview(rowLine(bot) ?? `${store.backendName(bot.backend)} · ${folderName(bot)}`)
  const room = store.myRooms.get(bot.id)
  const said = room ? memberPreview(store.chat(bot.id), room) : rowLine(bot)
  if (said != null) return messagePreview(shortSender(said, others))
  // An invited person's room has no member bots, only the agents it names; with no `members` (an older host) nobody is counted.
  return room ? groupCount(room.members ? people : 0, room.agents.length) : groupCount(others.length ? people : 1, bot.members.length)
}
