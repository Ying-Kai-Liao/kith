import type { CSSProperties, ReactNode } from 'react'
import { Block } from '../../blocks/Block'
import { BlockMark } from '../../blocks/BlockIcon'
import type { BlockHost } from '../../blocks/types'
import { LiveBot, type Face } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { FALLBACK_PAIR } from '../../components/kith/pair'
import { tintOf } from './agents'
import { asksOf, asOfWord, failedWord, footerLine, pageSections, pageTopics, sectionBlocks, ASKS_SHOWN, topicCount, type Page, type Section, type Topic } from './model'
import { TopicRow, type TopicItem } from './TopicList'

/** An agent as the page draws it: a face and its colour. */
export interface Who {
  name: string
  face: Face
  color: string
}

/** What a page needs from the app: who an agent is, and what a tap does. */
export interface PageHost {
  who: (agent: string) => Who | undefined
  blockHost: Omit<BlockHost, 'place'>
  now: number
  openTopic: (item: TopicItem) => void
  openAsk: (topic: Topic) => void
  allTopics: () => void
  reload: () => void
}

const Face16 = ({ who }: { who: Who }) => <LiveBot face={who.face} color={who.color} size={16} id={who.name} animated={false} />

function SectionView({ section, page, host }: { section: Section; page: Page; host: PageHost }) {
  const asOf = asOfWord(section, host.now)
  const failed = failedWord(section, host.now)
  const blocks = sectionBlocks(section)
  const filler = page.agent ? host.who(page.agent) : undefined
  return (
    <section className="pj-section" aria-label={section.title}>
      <div className="pj-head-plain">
        <h2 className="wk-title">{section.title}</h2>
        {section.new ? <span className="pj-new">New</span> : null}
        {asOf ? (
          <span className="pj-aside">
            {filler ? <Face16 who={filler} /> : null}
            {asOf}
          </span>
        ) : null}
      </div>
      {blocks.length ? (
        <div className="pj-blocks">
          {blocks.map((b, i) => <Block key={`${b.id}-${i}`} block={b} place="page" now={host.now} {...host.blockHost} />)}
        </div>
      ) : section.empty ? (
        <p className="pj-note">{section.empty}</p>
      ) : null}
      {failed ? (
        <button className="pj-failed press" aria-label={`${failed.replace(' · ', ', ')}. Retry.`} onClick={host.reload}>
          <BlockMark mark="refresh" size={13} />
          {failed}
        </button>
      ) : null}
    </section>
  )
}

/** The project's open questions as the host's Your-turn topics carry them, tinted by the agent; three, then "N more". */
function WaitingOn({ topics, host, more, showAll }: { topics: Topic[]; host: PageHost; more: boolean; showAll: () => void }) {
  const asks = asksOf(topics)
  if (!asks.length) return null
  const shown = more ? asks : asks.slice(0, ASKS_SHOWN)
  return (
    <section className="pj-section" aria-label="Waiting on you">
      <div className="pj-head-plain"><h2 className="wk-title">Waiting on you</h2></div>
      <div className="pj-asks">
        {shown.map(({ topic, ask }) => {
          // The agent that asked (the ask's chat), else the topic's last speaker.
          const who = host.who(ask.chat) ?? host.who([...topic.agents].reverse()[0] ?? '')
          const pair = who ? tintOf(who) : FALLBACK_PAIR
          return (
            <button key={topic.id} className="pj-ask press" style={{ '--pa': pair.a, '--pb': pair.b } as CSSProperties} onClick={() => host.openAsk(topic)}>
              {who ? <LiveBot face={who.face} color={who.color} size={24} id={who.name} animated={false} /> : null}
              <span>{ask.text}</span>
              <BlockMark mark="chevron" size={12} />
            </button>
          )
        })}
      </div>
      {asks.length > shown.length ? (
        <button className="pj-more-asks press" onClick={showAll}>
          {asks.length - shown.length} more
          <BlockMark mark="down" size={12} />
        </button>
      ) : null}
    </section>
  )
}

/** The page's last section: six topics (an ask first, then newest) and the count that opens the full list. */
export function TopicsSection({ topics, host }: { topics: TopicItem[]; host: PageHost }) {
  const all = topics.map((i) => i.topic)
  const byTopic = new Map(topics.map((i) => [i.topic, i]))
  return (
    <section className="pj-section" aria-label="Topics">
      <h2 className="wk-h">
        <button className="wk-head" data-nav="header" aria-label={`All topics, ${topicCount(all.length)}`} onClick={host.allTopics}>
          <span className="wk-title">Topics</span>
          <span className="wk-count">
            {topicCount(all.length)}
            <Icon name="chevron.right" size={10} weight="semibold" />
          </span>
        </button>
      </h2>
      {all.length ? (
        <div className="wk-rows">{pageTopics(all).map((t) => <TopicRow key={t.id} item={byTopic.get(t)!} open={host.openTopic} now={host.now} />)}</div>
      ) : (
        <p className="pj-note">No topics yet.</p>
      )}
    </section>
  )
}

/** The bound page: Waiting on you, the kind's sections in order, Topics, Files, the footer. The compact bar and the dock are the view's. */
export function ProjectPageBody({ page, topics, host, asksOpen, showAsks, files, footer }: {
  page: Page
  topics: TopicItem[]
  host: PageHost
  asksOpen: boolean
  showAsks: () => void
  /** The Files section, the host's like Topics. */
  files?: ReactNode
  footer?: ReactNode
}) {
  const all = topics.map((i) => i.topic)
  const owner = page.agent ? host.who(page.agent) : undefined
  return (
    <div className="pj-page">
      <WaitingOn topics={all} host={host} more={asksOpen} showAll={showAsks} />
      {pageSections(page).map((s) => <SectionView key={s.id} section={s} page={page} host={host} />)}
      {page.note ? <p className="pj-note">{page.note}</p> : null}
      <TopicsSection topics={topics} host={host} />
      {files}
      <p className="pj-footer">{footer ?? footerLine(page, owner?.name ?? null)}</p>
    </div>
  )
}
