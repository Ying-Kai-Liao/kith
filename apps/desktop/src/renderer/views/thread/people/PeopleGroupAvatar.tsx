import type { Bot } from '@shared/models'
import { useContext } from 'react'
import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { LiveBot } from '../../../components/Avatar'
import { PersonFace } from '../../../components/kith/PersonFace'
import type { BotStore } from '../../../store/bot-store'
import { StoreContext } from '../../../store/context'
import { useGroupPeople } from './people-chat'
import { roomAgentBots } from './room-agents'
import './people-chat.css'

interface Props {
  bot: Bot
  size: number
  fallback: React.ReactNode
}

/**
 * A group's own picture: the others in it, people first, never yourself. A group with no people keeps `fallback`.
 * `store` is for a row outside its computer's StoreContext (the sidebar lists several computers).
 */
export function PeopleGroupAvatar({ store: given, ...props }: Props & { store?: BotStore }) {
  const around = useContext(StoreContext)
  const store = given ?? around
  if (!store) return <>{props.fallback}</>
  return (
    <StoreContext.Provider value={store}>
      <Duo {...props} store={store} />
    </StoreContext.Provider>
  )
}

function Duo({ bot, size, store, fallback }: Props & { store: BotStore }) {
  const { faces, others } = useGroupPeople(bot)
  if (!others.length) return <>{fallback}</>
  const person = (i: number, s: number) => {
    const p = others[i]!
    const ref = faces.face(bot.id, p.person)
    return <PersonFace seed={ref.seed} sky={ref.sky} name={p.name} src={faces.photo(bot.id, ref)} size={s} />
  }
  // An invited person's room has no member bots, only the agents it names.
  const room = store.myRooms.get(bot.id)
  const agent = room ? roomAgentBots(room)[0] : store.members(bot)[0]
  const small = Math.round(size * 0.54)
  return (
    <span className="people-duo" style={{ width: size, height: size }} aria-hidden>
      <span className="people-duo-a">{person(0, others.length > 1 || agent ? Math.round(size * 0.72) : size)}</span>
      {others.length > 1 ? (
        <span className="people-duo-b">{person(1, small)}</span>
      ) : agent ? (
        <span className="people-duo-b disc" style={{ width: small, height: small }}>
          <LiveBot face={avatarImage(agent) ?? DEFAULT_IMAGE} color={agent.avatarColor} id={agent.id} size={Math.round(small * 0.78)} animated={false} />
        </span>
      ) : null}
    </span>
  )
}
