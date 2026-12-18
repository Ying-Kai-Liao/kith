import { useEffect, useMemo, useState } from 'react'
import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { isConnectCard } from '@shared/connect-card'
import { type Ask, type AsksModel, type AskTarget } from '@shared/asks'
import type { Bot, Entry } from '@shared/models'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'
import { BotAvatar } from '../../components/kith'
import { pairOf } from '../../components/kith/pair.ts'
import { useModel, useModels } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import type { FeedPost } from '../../store/feed-posts'
import { GuestPromptList } from '../GuestPromptList'
import { ConnectCard } from '../thread/ConnectCard'
import { LimitCard } from '../thread/LimitCard'
import { FeedCard } from './FeedCard'
import { isQuestion } from './feed-model'
import { FeedQuestion } from './FeedQuestion'
import './feed.css'

/** How often the Feed reads its first page again. */
const FEED_MS = 30_000

/** The room a post or an ask opens, and the message to land on there (the post's entry), when it names one. */
export type OpenFeed = (target: AskTarget, entry: string | null) => void

/** The entry a decision stands for, from its computer's store. */
function entryOf(stores: BotStore[], d: Ask): Entry | undefined {
  const store = stores.find((s) => s.computer.id === d.target.computerId)
  const id = d.id.slice(d.target.computerId.length + 1)
  return store?.entries.get(d.target.botId)?.find((e) => e.id === id)
}

/** An agent at its limit with an owner's run waiting: answered here, in the agent's colours. */
function LimitAsk({ store, decision, bot }: { store: BotStore; decision: Ask; bot?: Bot }) {
  useModel(store)
  const entry = decision.limit!
  return (
    <LimitCard
      entry={entry}
      pair={pairOf(bot?.avatarColor)}
      answering={store.answering.get(entry.id) ?? null}
      respond={(option) => store.respond(entry, option)}
      leading={bot ? <BotAvatar face={avatarImage(bot) ?? DEFAULT_IMAGE} color={bot.avatarColor} id={bot.id} size={24} animated={false} /> : undefined}
      board
    />
  )
}

/** A Connect card open in the Feed: the same card the chat draws, its button working here. */
function ConnectAsk({ store, entry }: { store: BotStore; entry: Entry }) {
  useModel(store)
  const author = store.bots.get(entry.data.author ?? entry.botId)
  return <ConnectCard entry={entry} store={store} agent={author?.name ?? entry.data.agent ?? 'The agent'} />
}

/** "coder wants to run a command": the agent, then what it asks, lower-cased after its name. */
const askLine = (d: Ask) => `${d.botName} ${d.question.charAt(0).toLowerCase()}${d.question.slice(1)}`

/** The asks folded into one row: their faces, who wants what, and Review. */
function MoreAsks({ asks, bots, review }: { asks: Ask[]; bots: (t: AskTarget) => Bot | undefined; review: () => void }) {
  const faces = asks.slice(0, 2).map((d) => bots(d.target))
  return (
    <div className="fd-more-asks">
      <span className="fd-more-faces">
        {faces.map((bot, i) => (bot ? <BotAvatar key={i} face={avatarImage(bot) ?? DEFAULT_IMAGE} color={bot.avatarColor} id={bot.id} size={30} animated={false} /> : <span key={i} className="fd-face-letter">{asks[i].botName.slice(0, 1).toUpperCase()}</span>))}
      </span>
      <span className="fd-more-text">
        <b>{asks.length} more {asks.length === 1 ? 'ask' : 'asks'}</b>
        <span> · {asks.map(askLine).join(', ')}</span>
      </span>
      <button type="button" className="fd-review" onClick={review}>Review</button>
    </div>
  )
}

/**
 * The Feed in the main pane: what is waiting on you first (the at-limit card, one question as it is asked, the rest
 * folded into a row, guests' requests), then every owned computer's posts, newest first. The asks come from `asks`
 * (`buildAsks`, every computer) and are answered by the same store-backed cards the chats use, so an answer here
 * is the answer there. Owner only: a joined computer gives no posts.
 */
export function FeedView({ asks, stores, open }: { asks: AsksModel; stores: BotStore[]; open: OpenFeed }) {
  const owned = useMemo(() => stores.filter((s) => s.isOwner), [stores])
  useModels(stores)
  const key = owned.map((s) => s.computer.id).join()
  useEffect(() => {
    const read = () => owned.forEach((s) => void s.feedPosts.load())
    read()
    const timer = setInterval(read, FEED_MS)
    return () => clearInterval(timer)
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps

  const [menu, setMenu] = useState<{ post: FeedPost; store: BotStore; at: { x: number; y: number } } | null>(null)
  const botOf = (t: AskTarget) => stores.find((s) => s.computer.id === t.computerId)?.bots.get(t.botId)

  const limits = asks.needsYou.filter((d) => d.limit)
  const questions = asks.needsYou.filter((d) => !d.guest && !d.limit)
  // Only an agent's question takes the open slot; a permission (run a command, read files) waits in the folded row.
  const first = questions.find((d) => {
    const e = entryOf(stores, d)
    return !!e && isQuestion(e)
  })
  const firstEntry = first ? entryOf(stores, first) : undefined
  const firstStore = first ? stores.find((s) => s.computer.id === first.target.computerId) : undefined
  // A Connect card is one tap: it shows open here with its button working, and leaves once it is resolved.
  const connects = questions.flatMap((d) => {
    const e = entryOf(stores, d)
    const store = stores.find((s) => s.computer.id === d.target.computerId)
    return e && store && isConnectCard(e) ? [{ d, e, store }] : []
  })
  const rest = questions.filter((d) => d !== first && !connects.some((c) => c.d === d))
  const asked = new Set(questions.map((d) => d.id.slice(d.target.computerId.length + 1)))

  // A host's own "your turn" post for a question that is open above is not shown twice.
  const posts = owned
    .flatMap((store) => store.feedPosts.posts.map((post) => ({ post, store })))
    .filter(({ post }) => !(post.kind === 'yourTurn' && post.source.entry && asked.has(post.source.entry)))
    .sort((a, b) => b.post.updatedAt - a.post.updatedAt || (a.post.id < b.post.id ? -1 : 1))
  const more = owned.some((s) => s.feedPosts.next !== null)
  const loadingMore = owned.some((s) => s.feedPosts.loadingMore)
  const hasAsks = asks.needsYou.length > 0

  const items = (): MenuItem[] => (menu ? [{ title: 'Hide', icon: 'eye.slash', action: () => void menu.store.feedPosts.hide(menu.post.id) }] : [])

  return (
    <div className="fd-view">
      <div className="fd-scroll">
        <div className="fd-page">
          {hasAsks ? (
            <div className="fd-asks">
              {limits.map((d) => {
                const store = stores.find((s) => s.computer.id === d.target.computerId)
                return store ? <LimitAsk key={d.id} store={store} decision={d} bot={botOf(d.target)} /> : null
              })}
              {first && firstEntry && firstStore ? (
                <FeedQuestion store={firstStore} entry={firstEntry} />
              ) : null}
              {connects.map(({ d, e, store }) => <ConnectAsk key={d.id} entry={e} store={store} />)}
              {rest.length ? <MoreAsks asks={rest} bots={botOf} review={() => open(rest[0].target, rest[0].id.slice(rest[0].target.computerId.length + 1))} /> : null}
              {stores.map((s) => <GuestPromptList key={s.computer.id} store={s} />)}
            </div>
          ) : null}
          {posts.map(({ post, store }) => (
            <FeedCard
              key={`${store.computer.id}/${post.id}`}
              post={post}
              store={store}
              open={() => open({ computerId: store.computer.id, botId: post.source.chat }, post.source.entry ?? null)}
              menu={(at) => setMenu({ post, store, at })}
            />
          ))}
          {!posts.length && !hasAsks && owned.every((s) => s.feedPosts.tried) ? <div className="fd-empty">Nothing new. Posts from your agents show up here.</div> : null}
          {more ? (
            <button type="button" className="fd-earlier" disabled={loadingMore} onClick={() => owned.forEach((s) => void s.feedPosts.loadMore())}>
              {loadingMore ? 'Loading…' : 'Earlier'}
            </button>
          ) : null}
        </div>
      </div>
      <AnchoredMenu open={menu !== null} onClose={() => setMenu(null)} point={menu?.at ?? null} items={items} />
    </div>
  )
}
