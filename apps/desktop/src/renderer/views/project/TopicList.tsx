import { useState } from 'react'
import { Icon } from '../../components/Icon'
import type { BotStore } from '../../store/bot-store'
import { rowState } from '../work/model'
import { Row, rowFacts } from '../work/Row'
import { groupTopics, limitGroups, PAGE_SIZE, type Topic } from './model'

/** A topic and the computer that holds it. */
export interface TopicItem {
  topic: Topic
  store: BotStore
}

/** One topic of a project, drawn as Work draws it. */
export function TopicRow({ item, open, now }: { item: TopicItem; open: (item: TopicItem) => void; now?: number }) {
  const { topic, store } = item
  const f = rowFacts(store, topic)
  return <Row title={topic.title} bot={f.bot} tint={f.tint} state={rowState(topic, f.working, now)} at={topic.updatedAt} now={now} onOpen={() => open(item)} />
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
          <div className="wk-rows">{g.topics.map((t) => <TopicRow key={t.id} item={byTopic.get(t)!} open={open} now={now} />)}</div>
        </section>
      ))}
      {total > shown ? <button className="pj-more press" onClick={() => setShown(shown + PAGE_SIZE)}>Load more topics</button> : null}
      {!total ? <p className="pj-empty">{query.trim() ? 'No topics match.' : 'No topics yet.'}</p> : null}
    </div>
  )
}
