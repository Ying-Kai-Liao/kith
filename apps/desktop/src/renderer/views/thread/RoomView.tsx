import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { isGroup, type Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { useStore } from '../../store/context'
import { liveVersion, mergeRoom } from '../../store/topic-rooms'
import type { BotStore } from '../../store/bot-store'
import { relativeTime } from './chat-items'
import { AttachmentList } from './Attachments'
import { MarkdownText } from './Markdown'
import { personName } from '@shared/person-name'
import { prompterWords } from './others-run'
import { viewerOf } from './person-post'
import { PersonMessage, usePersonNames } from './PersonMessage'
import { buildRoom, roomAgents, ROOM_PAGE, sendFrom, type RoomMessage, type RoomRow } from './room-model'
import './room.css'

const dayFormat = new Intl.DateTimeFormat(undefined, { weekday: 'long', month: 'short', day: 'numeric' })

/** An agent's face, or a plain disc for one this computer doesn't know. */
function Face({ store, id, size = 24 }: { store: BotStore; id: string; size?: number }) {
  const bot = store.bots.get(id)
  return bot ? <BotAvatar bot={bot} size={size} animated={false} /> : <span className="room-face-blank" style={{ width: size, height: size }} />
}

const name = (store: BotStore, id: string) => store.authorName(id)

function Message({ m }: { m: RoomMessage }) {
  const [open, setOpen] = useState(false)
  if (m.gist === null) return <div className="room-text"><MarkdownText text={m.text} /></div>
  return (
    <div className="room-text">
      {/* The summary reads through the same markdown as every other message, so its size matches. */}
      <MarkdownText text={open ? m.text : m.gist} />
      <button className="room-more press" onClick={() => setOpen((o) => !o)}>{open ? 'less' : `more · ${m.lines} lines`}</button>
    </div>
  )
}

/** What someone else asked, in the v52 `mline`: the asker in bold, then the text on one line (a click opens it whole). */
function PromptLine({ store, row }: { store: BotStore; row: Extract<RoomRow, { kind: 'prompt' }> }) {
  const [open, setOpen] = useState(false)
  const names = usePersonNames(row.botId ?? '')
  const who = row.who.kind === 'bot' ? name(store, row.who.name) : row.who.kind === 'agent' ? name(store, row.who.name ?? '') : prompterWords(row.who, row.who.kind === 'person' ? personName(row.who.name ?? '', undefined, names) : undefined)
  return (
    <>
      <button className={open ? 'room-mline open press' : 'room-mline press'} onClick={() => setOpen((o) => !o)}>
        <b>{who}</b>
        <span>{row.text.replace(/\s+/g, ' ')}</span>
      </button>
      {row.attachments ? <AttachmentList attachments={row.attachments} botId={row.botId!} leading /> : null}
    </>
  )
}

function RoomRowView({ store, row, more }: { store: BotStore; row: RoomRow; more: () => void }) {
  switch (row.kind) {
    case 'earlier':
      return <button className="room-earlier press" onClick={more}>{`Earlier · ${row.more} more`}</button>
    case 'day':
      return <div className="room-day">{dayFormat.format(new Date(row.at))}</div>
    case 'prompt':
      return <PromptLine store={store} row={row} />
    case 'kai':
      return (
        <>
          {row.text ? <div className="room-kai"><span>{row.text}</span></div> : null}
          {row.attachments ? <AttachmentList attachments={row.attachments} botId={row.botId!} /> : null}
        </>
      )
    case 'person':
      return <PersonMessage entry={row.entry} person={row.person} head={row.head} className="room-person" after={<time>{relativeTime.time(row.at)}</time>} />
    case 'group':
      return (
        <div className="room-group">
          <Face store={store} id={row.author} />
          <div className="room-body">
            <div className="room-head">
              <b>{name(store, row.author)}</b>
              {row.to ? <span className="room-to">{`→ @${name(store, row.to)}`}</span> : null}
              <time>{relativeTime.time(row.at)}</time>
            </div>
            {row.messages.map((m) => <Message key={m.id} m={m} />)}
          </div>
        </div>
      )
  }
}

/** The topic's PRs on one strip: number, title and where it stands. */
function PrStrip({ stops }: { stops: { n: number; title?: string | null; state?: string | null }[] }) {
  if (!stops.length) return null
  return (
    <div className="room-prs">
      {stops.map((p) => (
        <span key={p.n} className={p.state === 'merged' ? 'room-pr merged' : 'room-pr'}>
          <Icon name="arrow.triangle.pull" size={11} />
          <b>{`#${p.n}`}</b>
          {p.title ? <span>{p.title}</span> : null}
          {p.state ? <em>{p.state}</em> : null}
        </span>
      ))}
    </div>
  )
}

/**
 * The message box of a room: one `@agent` tag, the agent who spoke last unless one is picked; `@` lists the room's
 * agents first, "in this topic". Tagging two agents is two sends, so a pick swaps the tag.
 */
function RoomBox({ store, topicId, entries, inRoom }: { store: BotStore; topicId: string; entries: Entry[]; inRoom: string[] }) {
  const [text, setText] = useState('')
  const [picked, setPicked] = useState<string | null>(null)
  const [menu, setMenu] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [sending, setSending] = useState(false)
  const tag = picked ?? inRoom[0] ?? null
  const others = [...store.bots.values()].filter((b) => !isGroup(b) && !inRoom.includes(b.id) && !b.botGuest).map((b) => b.id)
  const from = tag ? sendFrom(entries, tag) : null
  const canSend = !!tag && !!from && !!text.trim() && !sending
  const send = async () => {
    if (!canSend || !tag || !from) return
    setSending(true)
    setError(null)
    try {
      await store.topicRooms.send(topicId, tag, text.trim(), from)
      setText('')
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setSending(false)
    }
  }
  return (
    <div className="room-box">
      {menu ? (
        <div className="room-pick" role="listbox">
          {[...inRoom.map((id) => ({ id, here: true })), ...others.map((id) => ({ id, here: false }))].map(({ id, here }) => (
            <button key={id} className="room-pick-row press" role="option" aria-selected={id === tag} onClick={() => { setPicked(id); setMenu(false) }}>
              <Face store={store} id={id} size={18} />
              <span>{name(store, id)}</span>
              {here ? <em>in this topic</em> : null}
            </button>
          ))}
        </div>
      ) : null}
      {error ? <div className="room-error">{error}</div> : null}
      <div className="room-field">
        {tag ? <button className="room-tag press" onClick={() => setMenu((m) => !m)} title="Ask another agent">{`@${name(store, tag)}`}</button> : null}
        <textarea
          rows={1}
          value={text}
          placeholder={tag ? `Tell ${name(store, tag)}…` : 'Nobody to ask here'}
          onChange={(e) => {
            // Typing "@" at the start opens the list, like the chat's own box.
            if (e.target.value === '@') { setMenu(true); setText(''); return }
            setText(e.target.value)
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send() }
          }}
        />
        <button className="room-send press" disabled={!canSend} onClick={() => void send()} aria-label={tag ? `Send to ${name(store, tag)}` : 'Send'}>
          <Icon name="arrow.up" size={13} weight="semibold" />
        </button>
      </div>
    </div>
  )
}

/**
 * A topic's room, opened from its divider: its messages, agent-to-agent talk included, none folded. No working steps: an
 * agent's reply shows once it is final. The manager's brief and any other prompt read as one line; an agent's replies sit
 * under one face and name. Opens at the newest.
 */
export function RoomView({ botId, topicId, back }: { botId: string; topicId: string; back: () => void }) {
  const store = useStore()
  const rooms = store.topicRooms
  const [limit, setLimit] = useState(ROOM_PAGE)
  const [failed, setFailed] = useState<string | null>(null)
  useEffect(() => {
    setLimit(ROOM_PAGE)
    setFailed(null)
    void rooms.open(topicId).catch((e) => setFailed(e instanceof Error ? e.message : String(e)))
    void rooms.loadTitles(true)
  }, [rooms, topicId])
  const fetched = rooms.entries(topicId)
  // The agents that spoke here have their lines live in the store too: those of this topic join what was fetched.
  const chats = new Set([botId, ...fetched.map((e) => e.botId)])
  const live = [...chats].flatMap((id) => store.allEntries(id).filter((e) => e.topicId === topicId))
  const entries = useMemo(() => mergeRoom(fetched, live), [fetched, liveVersion(live), rooms.version]) // eslint-disable-line react-hooks/exhaustive-deps
  const viewer = viewerOf(store, botId)
  const rows = useMemo(() => buildRoom(entries, limit, viewer), [entries, limit, viewer.member, viewer.owner]) // eslint-disable-line react-hooks/exhaustive-deps
  const inRoom = useMemo(() => roomAgents(entries), [entries])
  const topic = rooms.topic(topicId)
  const scroller = useRef<HTMLDivElement>(null)
  const newest = entries.reduce((m, e) => Math.max(m, e.updatedAt, e.createdAt), 0)
  const opened = useRef(false)
  // The room opens at the newest message and follows it while the reader is there.
  useLayoutEffect(() => {
    const el = scroller.current
    if (!el || !rows.length) return
    if (!opened.current || el.scrollHeight - el.scrollTop - el.clientHeight < 120) el.scrollTop = el.scrollHeight
    opened.current = true
  }, [rows.length, newest])
  return (
    <div className="room-view">
      <div className="room-top">
        <button className="room-back kith-glass press" onClick={back} aria-label="Back to the chat" title="Back to the chat"><Icon name="chevron.left" size={14} weight="semibold" /></button>
        <div className="room-title kith-glass">
          <b>{topic?.title ?? 'Chat'}</b>
          {inRoom.length ? <small>{inRoom.map((id) => name(store, id)).join(', ')}</small> : null}
        </div>
      </div>
      <PrStrip stops={topic?.stops ?? []} />
      <div className="room-scroll" ref={scroller}>
        <div className="room-content">
          {failed ? <div className="room-error">{failed}</div> : null}
          {rows.map((row) => <RoomRowView key={row.id} store={store} row={row} more={() => setLimit((n) => n + ROOM_PAGE)} />)}
          {!rows.length && !failed ? <div className="room-empty">Nothing here yet.</div> : null}
        </div>
      </div>
      <RoomBox store={store} topicId={topicId} entries={entries} inRoom={inRoom} />
    </div>
  )
}
