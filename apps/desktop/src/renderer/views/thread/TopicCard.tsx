import { useEffect, useLayoutEffect, useState, type ReactNode } from 'react'
import { isWorking, type Entry } from '@shared/models'
import { avatarImage } from '@shared/crew'
import { plainFirstLine, type Topic } from '@shared/topics'
import { BotAvatar, SkyPatch, pairOf } from '../../components/kith'
import { pairStyle } from '../../components/kith/pair'
import { PersonFace } from '../../components/kith/PersonFace'
import { useRoomFaces } from '../../store/room-faces'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, useContextMenu } from '../../components/Overlay'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useStore as useLiveStore } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { OpenCard } from './ChatRows'
import { classifyPrompt } from './others-run'
import { personName, type PersonNames } from '@shared/person-name'
import { personPost, viewerOf } from './person-post'
import { usePersonNames } from './PersonMessage'
import { relativeTime } from './chat-items'
import { OPEN_ROOM } from './room-model'
import type { ChatItem } from './flat-chat'
import { askRenameTopic } from './TopicPrompt'
import './topic.css'
import './others-fold.css'

type TopicItem = Extract<ChatItem, { kind: 'topic' }>

/** Who wrote a user or agent message in a topic: a key for counting faces, and the name its latest line starts with. */
function authorOf(store: BotStore, e: Entry, names: PersonNames) {
  if (e.kind === 'agent') {
    const id = e.data.author ?? e.botId
    return { key: `agent:${id}`, name: store.authorName(id), bot: id, patch: id }
  }
  const sender = e.data.sender
  if (sender?.botId) return { key: `bot:${sender.botId}`, name: sender.name ?? 'Bot', bot: null, patch: `bot:${sender.botId}` }
  // A person, whether posting here or asking through an agent from their own chat.
  const post = personPost(e, viewerOf(store, e.botId))
  const c = classifyPrompt(e)
  if (!post && !(c.by === 'other' && c.who.kind === 'person')) return { key: 'you', name: 'You', bot: null, patch: 'you' }
  const person = post ? post.person : c.by === 'other' ? (c.who.name ?? '') : ''
  return { key: `person:${person ?? 'owner'}`, name: personName(person, sender?.name, names), bot: null, patch: person ?? 'owner', sky: sender?.sky }
}

/** One face of a topic card: an agent's bot face, a person's face in a group, or a sky patch. */
function Face({ store, room, who }: { store: BotStore; room: string; who: ReturnType<typeof authorOf> }) {
  const faces = useRoomFaces(store)
  const bot = who.bot ? store.bots.get(who.bot) : undefined
  if (bot) return <BotAvatar face={avatarImage(bot) ?? 'group'} color={bot.avatarColor} id={bot.id} size={24} animated={false} />
  if (!who.key.startsWith('person:')) return <SkyPatch id={who.patch} you={who.key === 'you'} size={24} />
  const ref = faces.face(room, who.key === 'person:owner' ? null : who.patch, who.sky)
  return <PersonFace seed={ref.seed} sky={ref.sky} name={who.name} src={faces.photo(room, ref)} size={24} />
}

const firstLine = plainFirstLine

const OPEN_TOPIC = 'kith:open-topic'

/** The flow's topic change: the title between hairlines. A click opens the topic's card. */
export function TopicDivider({ topic, room = false }: { topic: Pick<Topic, 'id' | 'title'>; room?: boolean }) {
  return (
    <button className="topic-divider press" onClick={() => window.dispatchEvent(new CustomEvent(room ? OPEN_ROOM : OPEN_TOPIC, { detail: topic.id }))} title="Open the topic">
      <span>{topic.title}</span>
    </button>
  )
}

/**
 * A topic the owner split off: the run folds into this one card (the two faces, its title, the newest line, how many
 * messages, the time). A question inside that waits on the owner rises onto the card. Tap opens the rows as normal
 * chat rows, in place; the room goes on below. No context ring: a topic isn't a session.
 */
export function TopicCard({ item, renderRow, focusId }: { item: TopicItem; renderRow: (item: ChatItem) => ReactNode; focusId?: string | null }) {
  const store = useLiveStore()
  const [open, setOpen] = useState(false)
  const menu = useContextMenu()
  const { root, topic, entries } = item
  const names = usePersonNames(root.botId)
  // A jump to a message inside the topic (search, a notification) opens the card so the row itself can be reached.
  const holdsFocus = !!focusId && entries.some((e) => e.id === focusId)
  useLayoutEffect(() => {
    if (holdsFocus) setOpen(true)
  }, [holdsFocus, focusId])
  // The divider above the card, or anything else that opens this topic by its id.
  useEffect(() => {
    const onOpen = (e: Event) => {
      if ((e as CustomEvent<string>).detail === topic.id) setOpen(true)
    }
    window.addEventListener(OPEN_TOPIC, onOpen)
    return () => window.removeEventListener(OPEN_TOPIC, onOpen)
  }, [topic.id])
  const said = entries.filter((e) => e.kind === 'user' || e.kind === 'agent')
  const faces = new Map<string, ReturnType<typeof authorOf>>()
  for (const e of said) {
    const who = authorOf(store, e, names)
    if (faces.size < 2 && !faces.has(who.key)) faces.set(who.key, who)
  }
  const latest = said.filter((e) => firstLine(e.data.text)).at(-1)
  const newest = entries.reduce((m, e) => Math.max(m, e.createdAt), 0)
  const waiting = entries.filter((e) => e.kind === 'permission' && e.data.status === 'pending')
  // A turn still running in this chat, whose newest row is in the topic: the card shows it at work.
  const bot = store.bots.get(root.botId)
  const chatEnd = store.allEntries(root.botId).at(-1)
  const working = !!bot && isWorking(bot) && !!chatEnd && entries.some((e) => e.id === chatEnd.id)
  const owner = store.isOwner
  // Waiting on you: the card takes the colour pair of the agent that asked, at low strength.
  const tint = waiting.length ? pairStyle(pairOf(store.bots.get(waiting[0]!.data.author ?? waiting[0]!.botId)?.avatarColor)) : undefined
  return (
    <div className="chat-row notice">
      <div className={waiting.length ? 'topic-card waiting' : 'topic-card'} style={tint} onContextMenu={owner ? menu.onContextMenu : undefined}>
        <button className="topic-head press" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
          <span className="topic-faces">{[...faces.values()].map((who) => <Face key={who.key} store={store} room={root.botId} who={who} />)}</span>
          <span className="topic-main">
            <span className="topic-title-row">
              <span className="topic-title">{topic.title}</span>
              <span className="topic-time">{relativeTime.time(newest)}</span>
            </span>
            {latest ? <span className="topic-line">{`${authorOf(store, latest, names).name}: ${firstLine(latest.data.text)}`}</span> : null}
            <span className="topic-meta">
              {said.length === 1 ? '1 message' : `${said.length} messages`}
              {working ? <ThinkingOrb size={12} color="var(--secondary)" /> : null}
            </span>
          </span>
          <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.right" size={10} weight="semibold" /></span>
        </button>
        {waiting.map((e) => <div key={e.id} className="topic-needs"><OpenCard entry={e} /></div>)}
        {open ? (
          <div className="topic-rows">
            {item.inner.map((row) => <div key={row.id} data-item={row.id}>{renderRow(row)}</div>)}
          </div>
        ) : null}
      </div>
      <AnchoredMenu
        open={menu.open}
        onClose={menu.close}
        point={menu.point}
        items={() => [
          { title: 'Rename', icon: 'pencil', action: () => askRenameTopic(root) },
          { title: 'Unfold', icon: 'arrow.up.left.and.arrow.down.right', action: () => { void store.unfoldTopic(root).catch(() => {}) } },
        ]}
      />
    </div>
  )
}
