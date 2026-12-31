import { SharedFileView } from './SharedImage'
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { isGroup, isWorking, needsInput, type Bot, type Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { BotAvatar as KithBot } from '../../components/kith'
import { avatarImage } from '@shared/crew'
import { Hairline, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, useContextMenu, type MenuItem, type ReactionPick } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useStore as useLiveStore, useStoreRef as useStore } from '../../store/context'
import { QUICK_REACTIONS, type BotStore } from '../../store/bot-store'
import { activityPhrase } from './activity-phrase'
import { AttachmentList } from './Attachments'
import { relativeTime } from './chat-items'
import { MarkdownText } from './Markdown'
import { linkAt, linked, linkItems } from './Links'
import { ownerNameFrom, waitingFor } from '@shared/mac-role'
import { PermissionCard, type HeldCardProps } from './PermissionCard'
import { LimitCard } from './LimitCard'
import { limitOf } from '@shared/usage-limits'
import { AccessCard, KeyCard } from './SecretCards'
import { isSecretCard } from '@shared/secret-card'
import { isConnectCard } from '@shared/connect-card'
import { ConnectCard } from './ConnectCard'
import { confirmMessage, confirmTitle, heldIcon, heldRowOf, stoppedDivider } from '@shared/held-run'
import { ConnectionRequestCard } from '../marketplace/ConnectionRequestCard'
import { HandoffNotice } from './HandoffNotice'
import { AnsweredBy } from './AnsweredBy'
import { RoutineLine } from './RoutineLine'
import { HeldMark, HeldSendLine } from './HeldSendLine'
import { heldSend } from '@shared/held-send'
import { contextLine } from './context-hint'
import { groupReactions } from './reaction-groups'
import { FoldedPill } from './FoldedCard'
import { foldOf } from './fold-card'
import { callLineSuffix } from './call-line'
import { BotGuestAvatar, pairOf } from '../../components/kith'
import { botGuestSender } from '@shared/bot-guest-chat'
import { taskOf } from '@shared/tasks'
import { queuedLine } from '@shared/thread-writer'
import { quoteOf, quotesOf } from './reply-quote'
import { canUnsend, isOwnMessage, isUnsent, UNSENT_TEXT } from '@shared/room-unsend'
import { CardOrigin, HiddenMarker, roomNoticeFor, UnansweredLine } from './RoomChatBits'
import { targetsOf } from './task-target'
import { classifyPrompt, prompterWords } from './others-run'
import { personName, UNNAMED_PERSON, type PersonNames } from '@shared/person-name'
import { personPost, viewerOf } from './person-post'
import { PersonMessage, usePersonNames } from './PersonMessage'
import { cardAuthor } from './flat-chat'
import { GroupRow } from './people/GroupRow'
import { usePeopleChat } from './people/people-chat'
import { PersonText } from './people/PersonText'
import { roomAgentBot } from './people/room-agents'
import { richCardOf, type RichCard } from '@shared/rich-card'
import { resultView } from '@shared/result-card'
import { NewsCard, PlanCard, ResultCard, ScheduleCard } from './RichCards'
import { lateOf } from '@shared/conversation'
import { BotTag, LateTag } from './Tags'
import { topicMenuItems } from './TopicPrompt'
import { keepAgentMenuItems } from './KeepAgentPrompt'
import { usePresence } from '../../components/Overlay'
import { ownFold } from './own-fold'
import { plainFirstLine } from '@shared/topics'
import './others-fold.css'
import { artifactLinks } from './artifact-links'
import { ArtifactCards } from './ArtifactCards'
import { FollowUpChips, FollowUpReplyLine } from './FollowUpChip'

/** The first line of the message that opened the run a reply belongs to, for a late reply to quote; null when unknown. */
export function lateQuoteOf(store: BotStore, entry: Entry): string | null {
  if (entry.data.late !== true) return null
  const opening = store.conversations.get(entry.data.conversation)?.opening
  return opening ? quoteOf(store.allEntries(entry.botId).find((e) => e.id === opening)?.data.text) : null
}

export function reactionPick(store: BotStore, entry: Entry): ReactionPick {
  return { emoji: QUICK_REACTIONS, chosen: entry.data.reactions ?? [], toggle: (e) => store.react(entry, e) }
}

/** One chat-visible entry in the flat chat, with what can be done to it. */
export const ChatRow = memo(function ChatRow({ entry, groupStart, chat, lateQuote = null, prompt = false, focused = false }: {
  entry: Entry
  groupStart: boolean
  chat: Bot | null
  /** Someone else's message inside an open run of theirs: one line. */
  prompt?: boolean
  /** A jump (search) lands on this message: a folded one opens. */
  focused?: boolean
  /** A late reply's quote of the message that opened its run (the row can't follow the store itself). */
  lateQuote?: string | null
}) {
  const store = useStore()
  const peopleChat = usePeopleChat()
  // Reply is a quote above the composer; the host has no reply link.
  const quote = quoteOf(entry.data.text)
  // A reply to a task's message goes in that task.
  const reply = quote && !chat?.botGuest ? () => { quotesOf(store).set(entry.botId, quote); targetsOf(store).set(entry.botId, taskOf(entry)) } : undefined
  const guestSender = botGuestSender(chat, entry)
  const botPost = entry.kind === 'user' ? botPostOf(chat, entry, guestSender?.name) : null
  const person = entry.kind === 'user' && !botPost ? personPost(entry, viewerOf(store, entry.botId)) : null
  switch (entry.kind) {
    case 'user':
      if (isUnsent(entry)) return <UnsentRow entry={entry} />
      // An outside bot's own message (in its read-only chat, or in a group it was added to): the other party, on the
      // left with its picture, its name in Inter and a Bot capsule.
      if (botPost) {
        const late = lateOf(entry.data)
        return (
          <VStack align="flex-start" gap={4} className={groupStart || late ? 'chat-row group-start' : 'chat-row'}>
            <HStack gap={8}>
              <BotGuestAvatar provider={botPost.provider} size={24} />
              <span className="bot-name">{botPost.name}</span>
              <BotTag />
              {late ? <LateTag /> : null}
            </HStack>
            <VStack gap={4} className="chat-row-indent">
              {late ? <LateBubble entry={entry} reason={late.reason} quote={lateQuote} reply={reply} /> : <GuestBotBubble entry={entry} reply={reply} />}
              <HeldSendLine entry={entry} mark />
              <ReactionsRow entry={entry} />
            </VStack>
          </VStack>
        )
      }
      // Another person's message is a whole message on the left: never one line, never on the viewer's side.
      if (person) {
        return (
          <PersonMessage
            entry={entry}
            person={person.person}
            head={groupStart}
            className={groupStart ? 'chat-row group-start' : 'chat-row'}
            reactions={reactionPick(store, entry)}
            items={() => [
              ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
              ...(entry.data.text ? [{ title: 'Copy', icon: 'square.on.square', action: () => window.kith.app.copy(entry.data.text!) }] : []),
            ]}
          >
            <HeldSendLine entry={entry} mark />
            <ReactionsRow entry={entry} />
            <FollowUpChips entry={entry} />
            {entry.data.hiddenFrom?.length ? <HiddenMarker entry={entry} /> : null}
          </PersonMessage>
        )
      }
      // A held message keeps its own row: one line has no room for why it wasn't sent or for Retry.
      if (prompt && !heldSend(entry)) return <PromptRow entry={entry} />
      // Started by a schedule, manager, agent or person (a task's first message, a topic, a group): theirs, on the left, named.
      if (classifyPrompt(entry).by === 'other') {
        return (
          <VStack align="flex-start" gap={4} className={groupStart ? 'chat-row group-start' : 'chat-row'}>
            <PrompterName entry={entry} />
            <GuestBotBubble entry={entry} reply={reply} />
            <HeldSendLine entry={entry} mark />
            <ReactionsRow entry={entry} />
          </VStack>
        )
      }
      return (
        <VStack align="flex-end" gap={4} className={groupStart ? 'chat-row group-start' : 'chat-row'}>
          {peopleChat && groupStart ? <time className="group-own-time">{relativeTime.time(entry.createdAt)}</time> : null}
          <UserBubble entry={entry} botWorking={!!chat && isWorking(chat)} reply={reply} focused={focused} />
          <ReactionsRow entry={entry} />
          <FollowUpChips entry={entry} />
          {entry.data.hiddenFrom?.length ? <HiddenMarker entry={entry} /> : null}
        </VStack>
      )
    case 'agent': {
      if (entry.data.unanswered) return <UnansweredLine entry={entry} />
      const card = richCardOf(entry.data)
      // A late reply always names its author: it sits outside the flow it arrived in.
      const late = lateOf(entry.data)
      const body = (
        <>
          <FollowUpReplyLine entry={entry} />
          {card ? <AgentCard entry={entry} card={card} reply={reply} /> : late ? <LateBubble entry={entry} reason={late.reason} quote={lateQuote} reply={reply} /> : <AgentBubble entry={entry} reply={reply} />}
          <VStack gap={4} className={!peopleChat && chat && isGroup(chat) ? 'chat-row-indent' : undefined}>
            <RoutineLine entry={entry} />
            <AnsweredBy answeredBy={entry.data.answeredBy} />
            <ReactionsRow entry={entry} />
            <FollowUpChips entry={entry} />
            {entry.data.hiddenFrom?.length ? <HiddenMarker entry={entry} /> : null}
          </VStack>
        </>
      )
      const className = groupStart || late ? 'chat-row group-start' : 'chat-row'
      if (peopleChat) {
        const author = entry.data.author ?? entry.botId
        return (
          <GroupRow className={className} agent name={groupStart || late ? store.authorName(author) : null} time={relativeTime.time(entry.createdAt)} after={late ? <LateTag /> : null} face={<AgentFace botId={author} />}>
            {body}
          </GroupRow>
        )
      }
      return (
        <VStack align="flex-start" gap={4} className={className}>
          {groupStart || late ? <AuthorLabel botId={entry.data.author ?? entry.botId}>{late ? <LateTag /> : null}</AuthorLabel> : null}
          {body}
        </VStack>
      )
    }
    case 'permission':
      if (peopleChat) return <CardRow entry={entry} head={groupStart}><LivePermission entry={entry} /></CardRow>
      return (
        <VStack gap={4} className="chat-row group-start">
          {chat && isGroup(chat) ? <AuthorLabel botId={entry.data.author} /> : null}
          {entry.data.room && !(chat && isGroup(chat)) ? <CardOrigin entry={entry} /> : null}
          <LivePermission entry={entry} />
        </VStack>
      )
    default:
      if (peopleChat && cardAuthor(entry) !== undefined) {
        const rich = richCardOf(entry.data)
        return (
          <CardRow entry={entry} head={groupStart}>
            {entry.data.connectionRequest ? <ConnectionRequestCard entry={entry} />
              : entry.data.handoff ? <HandoffNotice entry={entry} card={entry.data.handoff} />
              : <div className="agent-inset">{rich!.type === 'schedule' ? <ScheduleCard entry={entry} card={rich!} /> : <PlanCard entry={entry} card={rich!} />}</div>}
          </CardRow>
        )
      }
      if (entry.data.connectionRequest) return <div className="chat-row group-start"><ConnectionRequestCard entry={entry} /></div>
      if (entry.data.handoff) return <div className="chat-row notice"><HandoffNotice entry={entry} card={entry.data.handoff} /></div>
      // A routine's "Created routine" notice is its Schedule card.
      if (richCardOf(entry.data)?.type === 'schedule') return <div className="chat-row group-start"><div className="agent-inset"><ScheduleCard entry={entry} card={richCardOf(entry.data)!} /></div></div>
      // A run's plan is one card that changes in place; an app without it shows the notice's text twin.
      if (richCardOf(entry.data)?.type === 'plan') return <div className="chat-row group-start"><div className="agent-inset"><PlanCard entry={entry} card={richCardOf(entry.data)!} /></div></div>
      // A person joining or leaving a room, and the waiting pointer (rooms with people).
      {
        const line = roomNoticeFor(entry, chat, store.isOwner)
        if (line) return <div className="chat-row notice">{line}</div>
      }
      // Any notice that roots a thread (a bot guest's conversation) opens it like a message does.
      return <div className="chat-row notice"><NoticeRow entry={entry} /></div>
  }
})

/** A card in a group with people: in the message column, with the agent's face and name only where its run starts. */
function CardRow({ entry, head, children }: { entry: Entry; head: boolean; children: React.ReactNode }) {
  const store = useStore()
  const author = cardAuthor(entry)
  const named = head && !!author
  return (
    <GroupRow className={head ? 'chat-row group-start' : 'chat-row'} agent name={named ? store.authorName(author) : null} time={relativeTime.time(entry.createdAt)} face={named ? <AgentFace botId={author} /> : null}>
      <div className="group-card">{children}</div>
    </GroupRow>
  )
}

/** A reply Jev sorted as a result: its card, which folds back to the reply in place ("Shown as text · Show as card"). */
function ResultReply({ entry, card, reply }: { entry: Entry; card: RichCard; reply?: () => void }) {
  const [asText, setAsText] = useState(false)
  if (asText || !resultView(card)) {
    return (
      <>
        <AgentBubble entry={entry} reply={reply} />
        {resultView(card) ? <button className="rc-button rc-as-text" onClick={() => setAsText(false)}>Shown as text · Show as card</button> : null}
      </>
    )
  }
  return <div className="agent-inset"><ResultCard card={card} showText={() => setAsText(true)} /></div>
}

/** An agent message drawn as its card. A brief's lead and tail stay the agent's words, as bubbles around it. */
function AgentCard({ entry, card, reply }: { entry: Entry; card: RichCard; reply?: () => void }) {
  if (card.type === 'result') return <ResultReply entry={entry} card={card} reply={reply} />
  if (card.type === 'schedule') return <div className="agent-inset"><ScheduleCard entry={entry} card={card} /></div>
  const words = (key: 'lead' | 'tail') => (typeof card.snapshot?.[key] === 'string' ? (card.snapshot[key] as string).trim() : '')
  const bubble = (text: string) => (text ? <AgentBubble entry={{ ...entry, data: { ...entry.data, text } }} reply={reply} /> : null)
  return (
    <>
      {bubble(words('lead'))}
      <div className="agent-inset"><NewsCard entry={entry} card={card} /></div>
      {bubble(words('tail'))}
    </>
  )
}

/** Under a tapped reply, at its bottom right: the time, then a 13 pt ring and "N% context" when the host sent a percent. */
function ContextLine({ entry }: { entry: Entry }) {
  const line = contextLine(relativeTime.time(entry.createdAt), entry.data.contextPercent)
  const r = 5.5
  const c = 2 * Math.PI * r
  return (
    <div className="context-line">
      <span className="context-line-time">{line.time}</span>
      {line.fill !== null && line.label ? (
        <>
          <svg className="context-ring" width={13} height={13} viewBox="0 0 13 13" aria-hidden>
            <circle cx="6.5" cy="6.5" r={r} className="context-ring-track" />
            <circle cx="6.5" cy="6.5" r={r} className="context-ring-arc" strokeDasharray={`${line.fill * c} ${c}`} transform="rotate(-90 6.5 6.5)" />
          </svg>
          <span className="context-line-label">{line.label}</span>
        </>
      ) : null}
    </div>
  )
}

/** Follows the store: the card shows a spinner while its answer is on its way. */
function LivePermission({ entry }: { entry: Entry }) {
  const store = useLiveStore()
  const [open, setOpen] = useState(false)
  const fold = foldOf(entry)
  // An approved card that still holds its old run keeps its Stop row, so it stays a card; so does a This session grant,
  // whose outcome line says while it lives (with Remove) and how it stopped.
  const folded = fold && !(entry.data.held || store.stoppedRuns.get(entry.id) || entry.data.sessionGrant)
  if (folded) {
    return (
      <div className="agent-inset">
        <FoldedPill fold={fold} time={relativeTime.time(entry.createdAt)} open={open} toggle={() => setOpen((o) => !o)} />
        {open ? <div className="folded-card-body"><OpenCard entry={entry} /></div> : null}
      </div>
    )
  }
  return <OpenCard entry={entry} />
}

/** The full card for an entry, pending or answered. */
export function OpenCard({ entry }: { entry: Entry }) {
  const store = useLiveStore()
  // Beside the card already, in a group with people.
  const faceless = usePeopleChat()
  const ownerName = ownerNameFrom(store.bots.get(entry.botId)?.activity)
  // A key request is its own card; an entry without data.card (or an old one) is the approval card as before.
  if (isSecretCard(entry)) {
    const author = store.bots.get(entry.data.author ?? entry.botId)
    const common = { entry, agent: author?.name ?? entry.data.agent ?? 'The agent', pair: pairOf(author?.avatarColor), answering: store.answering.get(entry.id) ?? null, respond: (o: string) => store.respond(entry, o) }
    return entry.data.card === 'account' ? <AccessCard {...common} /> : <KeyCard {...common} save={(account, values) => store.provideSecret(entry, account, values).then(() => undefined)} />
  }
  // An entry whose `data.connect` is missing or unreadable is not this card: it falls through to the approval card.
  if (isConnectCard(entry)) {
    const author = store.bots.get(entry.data.author ?? entry.botId)
    return <ConnectCard entry={entry} store={store} agent={author?.name ?? entry.data.agent ?? 'The agent'} />
  }
  if (limitOf(entry)) {
    const author = store.bots.get(entry.data.author ?? entry.botId)
    const at = new Date(entry.createdAt)
    return (
      <div className="agent-inset">
        <LimitCard
          entry={entry}
          pair={pairOf(author?.avatarColor)}
          answering={store.answering.get(entry.id) ?? null}
          respond={(o) => store.respond(entry, o)}
          waiting={waitingFor(entry, ownerName, store.isOwner)}
          leading={author && !faceless ? <BotAvatar bot={author} size={18} animated={false} /> : undefined}
          time={`${String(at.getHours()).padStart(2, '0')}:${String(at.getMinutes()).padStart(2, '0')}`}
        />
      </div>
    )
  }
  const author = store.bots.get(entry.data.author ?? entry.botId)
  return <PermissionCard entry={entry} hostName={store.hostName} answering={store.answering.get(entry.id) ?? null} respond={(o) => store.respond(entry, o)} waiting={waitingFor(entry, ownerName, store.isOwner)} pair={pairOf(author?.avatarColor)} agent={author ? { name: author.name, avatar: faceless ? undefined : <BotAvatar bot={author} size={24} animated={false} /> } : undefined} held={heldFor(entry, store, ownerName)} removeGrant={store.isOwner ? (id) => store.removeSessionGrant(id) : undefined} />
}

/** An approved card's held row (an old run holds its session): Stop is the owner's, others read who can stop it. */
function heldFor(entry: Entry, store: BotStore, ownerName: string | null): HeldCardProps | null {
  const held = entry.data.held
  const stopped = store.stoppedRuns.get(entry.id)
  const divider = stopped ? { text: stoppedDivider(stopped.kind, stopped.at), icon: heldIcon(stopped.kind) } : null
  if (!held || entry.data.status !== 'answered') return divider ? { model: null, confirm: { title: confirmTitle, message: '' }, stop: () => {}, stopped: divider } : null
  const agent = entry.data.agent || 'the agent'
  return {
    model: heldRowOf({ held, owner: store.isOwner, ownerName, phase: store.holderPhases.get(held.session) }),
    confirm: { title: confirmTitle, message: confirmMessage({ held, mac: store.hostName, agent }) },
    stop: () => store.stopHolder(entry),
    stopped: divider,
  }
}

/** Who wrote a message: the bot at 24 (no tile, soft shadow) and its name in Nunito 800. */
export function AuthorLabel({ botId, children }: { botId?: string | null; children?: React.ReactNode }) {
  const store = useStore()
  const bot = botId ? store.bots.get(botId) : undefined
  return (
    <HStack gap={8}>
      {bot ? <KithBot face={isGroup(bot) ? 'group' : (avatarImage(bot) ?? 'group')} color={bot.avatarColor} id={bot.id} size={24} animated={false} /> : null}
      <span className="kith-text-agent-name author-name">{store.authorName(botId)}</span>
      {children}
    </HStack>
  )
}

/** An agent in the face column, as it is drawn everywhere: no circle. */
function AgentFace({ botId }: { botId: string }) {
  const store = useStore()
  // An invited person has no bot for it: their rooms say how it is drawn.
  const bot = store.bots.get(botId) ?? roomAgentBot(store.myRooms.values(), botId, store.authorName(botId))
  return <KithBot face={isGroup(bot) ? 'group' : (avatarImage(bot) ?? 'group')} color={bot.avatarColor} id={bot.id} size={36} animated={false} />
}

/** A message's text with a right-click menu (with quick reactions on top). */
export function Bubble({ className, items, reactions, children }: { className: string; items: () => MenuItem[]; reactions?: ReactionPick; children: React.ReactNode }) {
  const menu = useContextMenu()
  // The link the menu was opened on: it gets Copy link and Open link on top.
  const [link, setLink] = useState<string | null>(null)
  return (
    <>
      <div className={className} onContextMenu={(e) => { setLink(linkAt(e)); menu.onContextMenu(e) }}>
        {children}
      </div>
      <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={() => [...linkItems(link), ...items()]} reactions={reactions} />
    </>
  )
}

/** The centered time label between runs of messages. */
export function TimeSeparator({ date }: { date: number }) {
  return <Text as="div" size="footnote" tone="tertiary" className="time-separator">{relativeTime.separator(date)}</Text>
}

const fullDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

/** Who sent a prompt that is not Kai's, in words (an agent or person by name, a schedule by its job, the others by what they are). */
function prompterName(store: BotStore, entry: Entry, names: PersonNames): string {
  const c = classifyPrompt(entry)
  if (c.by !== 'other') return UNNAMED_PERSON
  const { kind, name } = c.who
  return prompterWords(c.who, kind === 'agent' && name ? store.bots.get(name)?.name : kind === 'person' ? personName(name ?? '', undefined, names) : undefined)
}

function PrompterName({ entry }: { entry: Entry }) {
  const store = useStore()
  return <span className="bot-name">{prompterName(store, entry, usePersonNames(entry.botId))}</span>
}

/** What someone else sent, inside an open run: who in bold and what they said, on one line. */
function PromptRow({ entry }: { entry: Entry }) {
  const store = useStore()
  const names = usePersonNames(entry.botId)
  return (
    <div className="prompt-row" title={fullDate.format(entry.createdAt)}>
      <b>{prompterName(store, entry, names)}</b>
      <span>{plainFirstLine(entry.data.text) || 'Sent a message'}</span>
    </div>
  )
}

/** Whether Unsend shows on this message right now (checked when a row renders on hover or a menu opens, so no timer runs). */
function unsendable(store: BotStore, entry: Entry): boolean {
  const member = store.myRooms.has(entry.botId)
  const room = member || store.bots.get(entry.botId)?.kind === 'group'
  return canUnsend(entry, { room, member, now: Date.now() })
}

/** A message its author took back: the host keeps the row with no content, and it says so for everyone, with no actions. */
function UnsentRow({ entry }: { entry: Entry }) {
  const store = useStore()
  const own = isOwnMessage(entry, store.myRooms.has(entry.botId))
  return (
    <VStack align={own ? 'flex-end' : 'flex-start'} gap={4} className="chat-row">
      <Text as="div" size="footnote" tone="tertiary" className="message-unsent">{UNSENT_TEXT}</Text>
    </VStack>
  )
}

export function UserBubble({ entry, botWorking, reply, focused = false }: { entry: Entry; botWorking: boolean; reply?: () => void; focused?: boolean }) {
  const store = useStore()
  const [hovering, setHovering] = useState(false)
  // A long message of yours is its gist until you open it; a jump to it opens it.
  const folded = ownFold(entry.data.text)
  const [more, setMore] = useState(false)
  useLayoutEffect(() => {
    if (focused) setMore(true)
  }, [focused])
  const full = usePresence(more, 200)
  const peopleChat = usePeopleChat()
  const status = entry.data.status
  const held = heldSend(entry)
  const copy = () => entry.data.text && window.kith.app.copy(entry.data.text)
  const bubble = entry.data.text ? (
    <Bubble
      className="bubble user selectable"
      reactions={reactionPick(store, entry)}
      items={() => [
        ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
        { title: 'Copy', icon: 'square.on.square', action: copy },
        ...(unsendable(store, entry) ? [{ title: 'Unsend', icon: 'arrow.uturn.backward', action: () => store.unsend(entry) }] : []),
        ...topicMenuItems(store, entry),
        ...keepAgentMenuItems(store, entry),
      ]}
    >
      {folded ? (
        <>
          {more ? null : <span className="own-gist">{linked(folded.gist)}</span>}
          {full.mounted ? <div className={full.shown ? 'fold-more-body shown' : 'fold-more-body'}><div className="fold-more-inner">{linked(entry.data.text ?? '')}</div></div> : null}
        </>
      ) : peopleChat ? <PersonText entry={entry} /> : linked(entry.data.text)}
    </Bubble>
  ) : null
  return (
    <div className="message user" title={fullDate.format(entry.createdAt)} onMouseEnter={() => setHovering(true)} onMouseLeave={() => setHovering(false)}>
      <div className="message-body">
        {entry.data.attachments?.length ? <AttachmentList attachments={entry.data.attachments} botId={entry.botId} /> : null}
        {held && bubble ? <div className="held-bubble"><HeldMark entry={entry} />{bubble}</div> : bubble}
        {folded ? (
          <button className="own-more press" aria-expanded={more} onClick={() => setMore((m) => !m)}>
            {more ? 'less' : <>more · <b>{folded.lines} lines</b></>}
          </button>
        ) : null}
        {folded && entry.data.prompter?.kind === 'terminal' ? <span className="own-origin">in Claude Code, at your Mac</span> : null}
        {(status && status !== 'sent') || (hovering && unsendable(store, entry)) ? <UserStatus entry={entry} botWorking={botWorking} hovering={hovering} /> : null}
        {/* Beside the bubble, inside its hover region: showing them never changes the height. */}
        <MessageActions className="leading" visible={hovering} reactions={reactionPick(store, entry)} reply={reply} copy={copy} />
      </div>
    </div>
  )
}

function UserStatus({ entry, botWorking, hovering }: { entry: Entry; botWorking: boolean; hovering: boolean }) {
  const store = useStore()
  const [editing, setEditing] = useState(false)
  switch (entry.data.status) {
    case 'sending':
      return <Text size="caption2" tone="tertiary">Sending…</Text>
    case 'queued':
      return (
        <HStack as="span" gap={2}>
          <Text size="caption2" tone="tertiary">{queuedLine(entry.data.waitsFor, botWorking)}</Text>
          {store.isOwner && entry.data.text && !entry.data.attachments?.length && !entry.data.pasted?.length && !store.composerDrafts.get(entry.botId) && (
            <button className="queued-edit" disabled={editing} onClick={async () => {
              if (store.composerDrafts.get(entry.botId)) return store.setError('Finish your current draft before editing a queued message.')
              setEditing(true)
              if (await store.editQueued(entry)) targetsOf(store).set(entry.botId, entry.data.task ? 'new' : taskOf(entry))
              setEditing(false)
            }}>Edit</button>
          )}
          <IconButton title="Unsend" icon="arrow.uturn.backward" size={24} onClick={() => store.unsend(entry)} />
        </HStack>
      )
    case 'failed':
      if (heldSend(entry)) return <HeldSendLine entry={entry} />
      return (
        <HStack as="span" gap={2}>
          <Text size="caption2" weight="semibold" tone="danger" className="user-status-error">Failed to send</Text>
          <IconButton title="Resend" icon="arrow.clockwise" size={24} onClick={() => store.retry(entry)} />
          <IconButton title="Delete" icon="trash" size={24} onClick={() => store.discard(entry)} />
        </HStack>
      )
    case 'cancelled':
      return <Text size="caption2" tone="tertiary">Not sent</Text>
    default:
      return (
        <HStack as="span" gap={2}>
          <Text size="caption" tone="tertiary" className={hovering ? 'user-status-time shown' : 'user-status-time'}>{relativeTime.time(entry.createdAt)}</Text>
          {hovering && unsendable(store, entry) ? <IconButton title="Unsend" icon="arrow.uturn.backward" size={24} onClick={() => store.unsend(entry)} /> : null}
        </HStack>
      )
  }
}

/** An outside bot's message: an agent-style bubble on the left (reply and copy, no queue or unsend). */
function GuestBotBubble({ entry, reply }: { entry: Entry; reply?: () => void }) {
  const store = useStore()
  const copy = () => entry.data.text && window.kith.app.copy(entry.data.text)
  return (
    <div className="message agent" title={fullDate.format(entry.createdAt)}>
      <div className="message-body">
        <Bubble
          className="bubble agent selectable"
          reactions={reactionPick(store, entry)}
          items={() => [
            ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
            { title: 'Copy', icon: 'square.on.square', action: copy },
          ]}
        >
          <MarkdownText text={entry.data.text ?? ''} />
        </Bubble>
      </div>
    </div>
  )
}

export function AgentBubble({ entry, reply }: { entry: Entry; reply?: () => void }) {
  const store = useStore()
  const [hovering, setHovering] = useState(false)
  const [line, setLine] = useState(false)
  const copy = () => entry.data.text && window.kith.app.copy(entry.data.text)
  const artifacts = useMemo(() => artifactLinks(entry.data.text ?? ''), [entry.data.text])
  // A message that is only the link has nothing for a bubble; the card stands alone.
  const cardOnly = !entry.data.files?.length && artifacts.links.length > 0 && !artifacts.text
  // Scrolling the chat takes the line away again.
  useEffect(() => {
    if (!line) return
    const hide = () => setLine(false)
    window.addEventListener('scroll', hide, true)
    return () => window.removeEventListener('scroll', hide, true)
  }, [line])
  // A tap on the reply itself; links, buttons and a text selection keep their own meaning.
  const tap = (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest('a, button, input, textarea, summary, [role="button"]')) return
    if (window.getSelection()?.toString()) return
    setLine((v) => !v)
  }
  return (
    <div className="message agent" title={fullDate.format(entry.createdAt)} onMouseEnter={() => setHovering(true)} onMouseLeave={() => setHovering(false)}>
      <div className="message-body" onClick={tap}>
        {cardOnly ? null : <Bubble
          className={entry.data.files?.length ? "file-message" : "bubble agent"}
          reactions={reactionPick(store, entry)}
          items={() => [
            ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
            { title: 'Copy', icon: 'square.on.square', action: copy },
            ...topicMenuItems(store, entry),
          ]}
        >
          {entry.data.files?.length ? <div className="file-message-cards">{entry.data.files.map((file) => <SharedFileView key={file.id} entry={entry} file={file} />)}</div> : <MarkdownText text={artifacts.text} />}
        </Bubble>}
        {entry.data.files?.length ? null : <ArtifactCards links={artifacts.links} />}
        {line ? <ContextLine entry={entry} /> : null}
        <MessageActions className="trailing" visible={hovering} reactions={reactionPick(store, entry)} reply={reply} copy={copy} />
      </div>
    </div>
  )
}

export function NoticeRow({ entry }: { entry: Entry }) {
  const text = entry.data.text ?? ''
  if (ROOM_NOTICES.has(entry.data.notice ?? '')) return <RoomNotice text={text} bot={entry.data.bot} />
  const call = callLineSuffix(entry.data, entry.createdAt)
  if (call !== null) {
    return (
      <HStack justify="center" gap={6}>
        <Icon name="waveform" size={10} color="var(--secondary)" />
        <Text size="footnote" tone="secondary" tabular>{`${text}${call}`}</Text>
      </HStack>
    )
  }
  switch (entry.data.style) {
    case 'divider':
      return (
        <HStack gap={10} className="chat-notice-divider">
          <Hairline grow />
          <Text size="caption2" tone="tertiary" className="chat-notice-divider-text">{text}</Text>
          <Hairline grow />
        </HStack>
      )
    case 'error':
      return (
        <HStack align="flex-start" gap={8} className="chat-notice-error">
          <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" />
          <Text size="footnote" tone="text" className="selectable">{text}</Text>
        </HStack>
      )
    default:
      return <Text as="div" size="footnote" tone="secondary" className="chat-notice">{text}</Text>
  }
}

/**
 * The bot's live activity line: a turning orb, what it's doing and for how long. Clicking it
 * unfolds what the bot is thinking right now.
 */
export function WorkingIndicator({ bot, thinking: live, plain = false }: { bot: Bot; thinking: string | null; /** In a group with people: "Working…" and the time, never the step. */ plain?: boolean }) {
  const [expanded, setExpanded] = useState(false)
  const waiting = needsInput(bot)
  const thinking = plain ? null : live
  return (
    <HStack gap={10} className="agent-inset">
      <button className="working" disabled={!thinking} onClick={() => setExpanded((e) => !e)} aria-expanded={thinking ? expanded : undefined}>
        <HStack as="span" gap={8}>
          <ThinkingOrb state={waiting ? 'listening' : 'working'} size={16} color={waiting ? 'var(--warning)' : 'var(--secondary)'} />
          <Text size="subheadline" tone={waiting ? 'attention' : 'secondary'} truncate>{waiting ? 'Needs your approval' : activityPhrase(plain ? null : bot.activity)}</Text>
          {bot.startedAt ? <Timer since={bot.startedAt} /> : null}
          {thinking ? (
            <HStack as="span" align="stretch" className={expanded ? 'working-chevron expanded' : 'working-chevron'}>
              <Icon name="chevron.down" size={10} weight="semibold" color="var(--tertiary)" />
            </HStack>
          ) : null}
        </HStack>
        {expanded && thinking ? (
          <div className="selectable thinking" ref={(el) => {
            if (el) el.scrollTop = el.scrollHeight
          }}>
            {thinking}
          </div>
        ) : null}
      </button>
    </HStack>
  )
}

/**
 * The working line of a group with people: in the message column, under its agent's face and name unless it follows
 * that agent's own message. `agent` is null when the app can't tell which one is at work.
 */
export function PeopleWorking({ bot, agent, head, thinking }: { bot: Bot; agent: string | null; head: boolean; thinking: string | null }) {
  const store = useStore()
  const named = head && !!agent
  return (
    <GroupRow className="people-working" agent name={named ? store.authorName(agent) : null} face={named ? <AgentFace botId={agent} /> : null}>
      <WorkingIndicator bot={bot} thinking={thinking} plain />
    </GroupRow>
  )
}

/** `Text(date, style: .timer)`: 0:42, 12:05, 1:02:33. */
function Timer({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])
  const s = Math.max(0, Math.floor((now - since) / 1000))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = String(s % 60).padStart(2, '0')
  return <Text size="footnote" tone="tertiary" tabular>{h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`}</Text>
}

/** The user's reactions under a message; clicking one takes it back. */
export function ReactionsRow({ entry }: { entry: Entry }) {
  const store = useStore()
  const groups = groupReactions(entry.data.reactions)
  if (!groups.length) return null
  return (
    <HStack align="stretch" gap={4}>
      {groups.map(({ emoji, count, mine }) => (
        <button key={emoji} className={mine ? 'press reaction-chip mine' : 'press reaction-chip'} title={`Remove ${emoji}`} aria-label={`Remove reaction ${emoji}`} onClick={() => store.react(entry, emoji)}>
          <Text size="body">{emoji}</Text>
          <span className="reaction-count">{count}</span>
        </button>
      ))}
    </HStack>
  )
}

/** Compact actions beside the bubble: a reaction strip, reply, and more (copy). */
function MessageActions({ visible, className, reactions, reply, copy }: {
  visible: boolean
  className: string
  reactions: ReactionPick
  reply?: () => void
  copy: () => void
}) {
  const [menu, setMenu] = useState<'reactions' | 'more' | null>(null)
  const smile = useRef<HTMLButtonElement>(null)
  const more = useRef<HTMLButtonElement>(null)
  const shown = visible || menu !== null
  return (
    <div className={`message-actions ${className} ${shown ? 'shown' : ''}`} aria-hidden={!shown}>
      <button ref={smile} className="message-action" title="Add reaction" aria-label="Add reaction" onClick={() => setMenu('reactions')}>
        <Icon name="face.smiling" size={14} />
      </button>
      {reply ? <IconButton title="Reply" icon="arrowshape.turn.up.left" size={26} onClick={reply} /> : null}
      <button ref={more} className="message-action" title="More message actions" aria-label="More message actions" onClick={() => setMenu('more')}>
        <Icon name="ellipsis" size={14} />
      </button>
      <AnchoredMenu open={menu === 'reactions'} onClose={() => setMenu(null)} anchor={smile} items={() => []} reactions={reactions} />
      <AnchoredMenu
        open={menu === 'more'}
        onClose={() => setMenu(null)}
        anchor={more}
        items={() => [{ title: 'Copy', icon: 'square.on.square', action: copy }]}
      />
    </div>
  )
}

/** What the host writes into a group when an outside bot joins, leaves, passes or doesn't answer. */
const ROOM_NOTICES = new Set(['botJoined', 'botLeft', 'botPassed', 'botTimedOut'])

/** A quiet room line; the bot's name in it carries its Bot capsule. */
function RoomNotice({ text, bot }: { text: string; bot?: { name?: string } }) {
  const name = bot?.name?.trim()
  const named = !!name && text.startsWith(name)
  return (
    <HStack gap={10} className="chat-notice-divider">
      <Hairline grow />
      <Text size="caption2" tone="tertiary" className="chat-notice-divider-text">
        {named ? <>{name}<BotTag />{text.slice(name.length)}</> : text}
      </Text>
      <Hairline grow />
    </HStack>
  )
}

/** Who wrote an outside bot's message and what to call it: its bot-guest chat, or a group it is in. */
function botPostOf(chat: Bot | null, entry: Entry, guestName: string | undefined): { name: string; provider: string } | null {
  const sender = entry.data.sender
  if (!sender?.botId || !chat || !(chat.botGuest || isGroup(chat))) return null
  return { name: guestName ?? (sender.name?.trim() || 'Bot'), provider: chat.botGuest?.provider ?? sender.provider ?? '' }
}

/** A reply that came after its run was over: an outlined bubble that quotes the message it answers, and why it starts nothing. */
function LateBubble({ entry, reason, quote, reply }: { entry: Entry; reason: string | null; quote: string | null; reply?: () => void }) {
  const store = useStore()
  const copy = () => entry.data.text && window.kith.app.copy(entry.data.text)
  return (
    <div className="message agent" title={fullDate.format(entry.createdAt)}>
      <div className="message-body">
        <Bubble
          className="bubble agent late selectable"
          reactions={reactionPick(store, entry)}
          items={() => [
            ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
            { title: 'Copy', icon: 'square.on.square', action: copy },
          ]}
        >
          {quote ? (
            <div className="late-quote">
              <Icon name="arrowshape.turn.up.left" size={10} color="var(--secondary)" />
              <span>{quote}</span>
            </div>
          ) : null}
          <MarkdownText text={entry.data.text ?? ''} />
        </Bubble>
        {reason ? <Text as="div" size="footnote" tone="secondary" className="late-reason">{reason}</Text> : null}
      </div>
    </div>
  )
}
