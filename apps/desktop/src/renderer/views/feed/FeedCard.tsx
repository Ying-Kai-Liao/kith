import { useEffect, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react'
import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { decodeBlocks } from '@shared/blocks-contract.gen'
import type { Bot, SharedFile } from '@shared/models'
import { isTask, taskTitle } from '@shared/tasks'
import { Block } from '../../blocks/Block'
import { placeHolds } from '../../blocks/model'
import { BotAvatar } from '../../components/kith'
import { Icon } from '../../components/Icon'
import type { BotStore } from '../../store/bot-store'
import type { FeedPost } from '../../store/feed-posts'
import { findBot, resolver } from '../project/agents'
import { ago, attachmentOf, linkCaption, MERGES_SHOWN, mergeItems, numberText, openableUrl, pageName, runItems } from './feed-model'

const stop = (e: MouseEvent | KeyboardEvent) => e.stopPropagation()

/** The task the post came from, by title ("Onboarding"); nothing for a chat without one. */
function topicOf(store: BotStore, post: FeedPost): string | null {
  const thread = post.source.thread
  if (!thread) return null
  const root = store.entries.get(post.source.chat)?.find((e) => e.id === thread)
  return root && isTask(root) ? taskTitle(root) : null
}

const byteText = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)} MB` : n >= 1000 ? `${Math.round(n / 1000)} KB` : `${n} B`)

/** A picture the post keeps, read through the chat's own file read and shown once it arrives. */
function Shot({ store, entry, file }: { store: BotStore; entry: string; file: SharedFile }) {
  const [src, setSrc] = useState<string | null>(null)
  useEffect(() => {
    let url: string | null = null
    let alive = true
    void store.fileDownloads.bytes(store.client, entry, file).then((bytes) => {
      if (!alive || !bytes) return
      url = URL.createObjectURL(new Blob([bytes as BlobPart]))
      setSrc(url)
    })
    return () => {
      alive = false
      if (url) URL.revokeObjectURL(url)
    }
  }, [store, entry, file.id]) // eslint-disable-line react-hooks/exhaustive-deps
  return src ? <img className="fd-shot" src={src} alt="" draggable={false} /> : <div className="fd-shot fd-shot-wait" />
}

function PageCard({ store, post, file, shot }: { store: BotStore; post: FeedPost; file: SharedFile | null; shot: SharedFile | null }) {
  const [error, setError] = useState(false)
  const entry = post.source.entry
  const open = async (e: MouseEvent) => {
    // A page with its file opens in its own window; one without falls through to the card (the chat).
    if (!file || !entry) return
    stop(e)
    setError(false)
    const bytes = await store.fileDownloads.bytes(store.client, entry, file)
    if (!bytes) return setError(true)
    await window.kith.pages.open(file.id, file.name, bytes, store.authorName(post.source.chat)).catch(() => setError(true))
  }
  return (
    <button type="button" className="fd-pagecard" onClick={(e) => void open(e)} aria-label={file ? `Open page ${pageName(file, post.title)}` : 'Page'}>
      {shot && entry ? <Shot store={store} entry={entry} file={shot} /> : <span className="fd-shot fd-shot-icon" aria-hidden><Icon name="doc.text" size={24} color="var(--kith-muted)" /></span>}
      <span className="fd-pagecard-text">
        <b>{pageName(file, post.title)}</b>
        <small className={error ? 'bad' : ''}>{error ? 'Could not open the page. Try again.' : 'Page'}</small>
      </span>
    </button>
  )
}

function Attachment({ store, post }: { store: BotStore; post: FeedPost }) {
  if (post.kind === 'merges') {
    const items = mergeItems(post)
    if (items.length) return <Merges items={items} />
  }
  if (post.kind === 'failing') {
    const runs = runItems(post)
    if (runs.length) return <div className="fd-runs" aria-label="Last runs">{runs.slice().reverse().map((ok, i) => <span key={i} className={ok ? 'ok' : 'bad'} />)}</div>
  }
  const a = attachmentOf(post)
  switch (a.type) {
    case 'number':
      return (
        <div className="fd-number">
          <b>{numberText(a.value)}</b>
          {a.unit ? <span>{a.unit}</span> : null}
          {a.delta ? <em className={a.tone ?? ''}>{a.delta > 0 ? '+' : '-'}{numberText(Math.abs(a.delta))}</em> : null}
        </div>
      )
    case 'page':
      return <PageCard store={store} post={post} file={a.file} shot={a.shot} />
    case 'file':
    case 'video':
      return (
        <div className="fd-row">
          <Icon name={a.type === 'video' ? 'play.rectangle' : 'doc'} size={18} color="var(--kith-muted)" />
          <span className="fd-row-name">{a.file.name}</span>
          <span className="fd-row-meta">{byteText(a.file.size)}</span>
        </div>
      )
    case 'link': {
      const url = openableUrl(a.url)
      return (
        <button type="button" className="fd-row" disabled={!url} onClick={(e) => { stop(e); if (url) window.kith.app.openExternal(url) }}>
          <Icon name="link" size={16} color="var(--kith-muted)" />
          <span className="fd-row-name">{linkCaption(a.url)}</span>
          <Icon name="arrow.up.right" size={11} color="var(--kith-muted)" />
        </button>
      )
    }
    case 'blocks': {
      const blocks = decodeBlocks(a.blocks)
      // Blocks the Feed place doesn't hold would draw only their fallback: that is a plain line, not a framed card.
      if (!blocks.some((b) => b.type !== 'unknown' && placeHolds('feed', b.type))) {
        const text = a.twin || blocks.map((b) => b.fallback).filter(Boolean).join(' ')
        return text ? <p className="fd-line">{text}</p> : null
      }
      const resolveAgent = resolver([store])
      return (
        <div className="fd-blocks" onClick={stop}>
          {blocks.map((b, i) => (
            <Block key={`${b.id}-${i}`} block={b} place="feed" resolveAgent={resolveAgent} onOpen={(t) => { const url = t.to === 'url' && t.href ? openableUrl(t.href) : null; if (url) window.kith.app.openExternal(url) }} />
          ))}
        </div>
      )
    }
    case 'none':
      return null
  }
}

/** A day's merged PRs: three show, the rest sit behind one line. */
function Merges({ items }: { items: { id: string; title: string }[] }) {
  const [all, setAll] = useState(false)
  const shown = all ? items : items.slice(0, MERGES_SHOWN)
  return (
    <div className="fd-merges">
      {shown.map((m) => (
        <div key={m.id} className="fd-merge"><code>#{m.id.replace(/^#/, '')}</code><span>{m.title}</span></div>
      ))}
      {items.length > shown.length ? <button type="button" className="fd-more" onClick={(e) => { stop(e); setAll(true) }}>+{items.length - shown.length} more</button> : null}
    </div>
  )
}

function Face({ bot, name }: { bot: Bot | undefined; name: string }) {
  return bot ? (
    <BotAvatar face={avatarImage(bot) ?? DEFAULT_IMAGE} color={bot.avatarColor} id={bot.id} size={36} animated={false} />
  ) : (
    <span className="fd-face-letter" aria-hidden>{name.slice(0, 1).toUpperCase()}</span>
  )
}

/**
 * One post: the agent's face, name, topic and time; a bold title; one line; at most one attachment. A click opens the
 * chat it came from; a right-click offers Hide. A kind the app doesn't know is the plain card.
 */
export function FeedCard({ post, store, open, menu }: {
  post: FeedPost
  store: BotStore
  open: () => void
  menu: (at: { x: number; y: number }) => void
}): ReactNode {
  const hit = findBot([store], post.source.chat) ?? findBot([store], post.agent)
  const name = hit?.bot.name ?? post.agent
  const topic = topicOf(store, post)
  const onKey = (e: KeyboardEvent) => {
    if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault()
      open()
    }
  }
  return (
    <article
      className="fd-card"
      role="button"
      tabIndex={0}
      aria-label={`${name}: ${post.title}`}
      onClick={open}
      onKeyDown={onKey}
      onContextMenu={(e) => { e.preventDefault(); menu({ x: e.clientX, y: e.clientY }) }}
    >
      <div className="fd-face"><Face bot={hit?.bot} name={name} /></div>
      <div className="fd-body">
        <div className="fd-head">
          <b>{name}</b>
          {topic ? <span className="fd-topic">{topic}</span> : null}
          <span className="fd-time">{topic ? '· ' : ''}{ago(post.updatedAt)}</span>
          {post.kind === 'yourTurn' ? <span className="fd-tag">Your turn</span> : null}
        </div>
        <h3 className="fd-title">{post.title}</h3>
        {post.line ? <p className="fd-line">{post.line}</p> : null}
        <Attachment store={store} post={post} />
      </div>
    </article>
  )
}
