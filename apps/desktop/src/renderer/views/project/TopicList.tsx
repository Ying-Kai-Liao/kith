import { useState } from 'react'
import { LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import type { BotStore } from '../../store/bot-store'
import { rowTime } from '../crew/row-time'
import { faceOfBot } from './agents'
import { groupTopics, limitGroups, PAGE_SIZE, type Topic } from './model'

/** A topic and the computer that holds it. */
export interface TopicItem {
  topic: Topic
  store: BotStore
}

/** One topic: the face of the agent that spoke last, its title, the open question or the last line, the time. Desktop list scale: face 40, 15, 13, 12. */
export function TopicRow({ item, open }: { item: TopicItem; open: (item: TopicItem) => void }) {
  const { topic, store } = item
  const bot = [...topic.agents].reverse().map((id) => store.bots.get(id)).find((b) => !!b)
  const face = bot ? faceOfBot(bot) : undefined
  const line = topic.ask?.text ?? topic.lastLine ?? ''
  return (
    <button className="pj-topic press" onClick={() => open(item)}>
      <span className="pj-topic-face">{face ? <LiveBot face={face.face} color={face.color} size={40} id={bot!.id} animated={false} /> : <i className="pj-topic-blank" />}</span>
      <span className="pj-topic-text">
        <b>{topic.title}</b>
        {line ? (
          <small>
            {topic.ask ? <i className="pj-dot" aria-label="Your turn" /> : null}
            {line}
          </small>
        ) : null}
      </span>
      <time>{rowTime(topic.updatedAt)}</time>
    </button>
  )
}

/**
 * The unbound page, and "All topics" of a bound one: a port of the iOS project page. Your turn, Last 3 days, Earlier;
 * 12 rows, then "Load more topics"; a capsule search over title, ask and project.
 */
export function TopicList({ items, open, now = Date.now() }: { items: TopicItem[]; open: (item: TopicItem) => void; now?: number }) {
  const [query, setQuery] = useState('')
  const [shown, setShown] = useState(PAGE_SIZE)
  const byTopic = new Map(items.map((i) => [i.topic, i]))
  const groups = groupTopics(items.map((i) => i.topic), now, query)
  const total = groups.reduce((n, g) => n + g.topics.length, 0)
  const cut = limitGroups(groups, shown)
  return (
    <div className="pj-list">
      <label className="pj-search">
        <Icon name="magnifyingglass" size={14} color="var(--kith-muted)" />
        <input value={query} onChange={(e) => { setQuery(e.target.value); setShown(PAGE_SIZE) }} placeholder="Search topics" aria-label="Search topics" />
      </label>
      {cut.map((g) => (
        <section key={g.title} className="pj-group">
          <h3 className="pj-group-title">{g.title}</h3>
          {g.topics.map((t) => <TopicRow key={t.id} item={byTopic.get(t)!} open={open} />)}
        </section>
      ))}
      {total > shown ? <button className="pj-more press" onClick={() => setShown(shown + PAGE_SIZE)}>Load more topics</button> : null}
      {!total ? <p className="pj-empty">{query.trim() ? 'No topics match.' : 'No topics yet.'}</p> : null}
    </div>
  )
}
