import { useEffect } from 'react'
import { Icon } from '../../components/Icon'
import { IconButton } from '../../components/Controls'
import { CountBadge } from '../../components/kith'
import { isWorkingIn } from '@shared/models'
import { useModels } from '../../lib/observable'
import type { Home } from '../../store/app-model'
import type { BotStore } from '../../store/bot-store'
import { feedLine, RECENT_POST_MS, workLine } from './home-rows'

/** How often the sidebar reads the Feed's first page, for the line under its row. */
const FEED_MS = 30_000

const ICONS: Record<Home, string> = { feed: 'list.bullet.rectangle', work: 'briefcase' }
const TITLES: Record<Home, string> = { feed: 'Feed', work: 'Work' }

export interface HomeLines {
  feed: string
  work: string
  /** Every ask waiting on the owner: the badge on Feed. */
  asks: number
}

/** The lines under Feed and Work, read from the owned computers' stores. Rereads the Feed itself, so the line stays fresh while it is closed. */
export function useHomeLines(stores: BotStore[], asks: number): HomeLines {
  const owned = stores.filter((s) => s.isOwner)
  useModels(owned)
  const key = owned.map((s) => s.computer.id).join()
  useEffect(() => {
    const read = () => owned.forEach((s) => void s.feedPosts.load())
    read()
    const timer = setInterval(read, FEED_MS)
    return () => clearInterval(timer)
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
  const since = Date.now() - RECENT_POST_MS
  const posters = owned
    .flatMap((s) => s.feedPosts.posts.filter((p) => p.updatedAt >= since).map((p) => ({ at: p.updatedAt, name: s.bots.get(p.source.chat)?.name ?? p.agent })))
    .sort((a, b) => b.at - a.at)
    .map((p) => p.name)
  const working = owned.reduce((n, s) => n + s.roster.filter((b) => isWorkingIn(b, b.id, null) || b.status === 'working').length, 0)
  return { feed: feedLine(posters, asks), work: workLine(working), asks }
}

function HomeRow({ home, line, count = 0, selected, onOpen }: { home: Home; line: string; count?: number; selected: boolean; onOpen: () => void }) {
  return (
    <button className={`roster-row cs-row cs-home ${selected ? 'selected' : ''}`} aria-current={selected || undefined} onClick={onOpen}>
      <span className="cs-home-tile" aria-hidden>
        <Icon name={ICONS[home]} size={16} weight="medium" />
      </span>
      <span className="cs-row-main">
        <span className="cs-row-top">
          <span className="cs-row-name group">{TITLES[home]}</span>
        </span>
        <span className="cs-row-status">{line}</span>
      </span>
      {count > 0 ? <CountBadge count={count} label={`${count} ${count === 1 ? 'ask' : 'asks'} waiting`} /> : null}
    </button>
  )
}

/** Feed and Work: the first two rows above the chats. The badge is on Feed only. */
export function HomeRows({ lines, home, open }: { lines: HomeLines; home: Home | null; open: (h: Home) => void }) {
  return (
    <div className="cs-home-rows" role="group" aria-label="Feed and Work">
      <HomeRow home="feed" line={lines.feed} count={lines.asks} selected={home === 'feed'} onOpen={() => open('feed')} />
      <HomeRow home="work" line={lines.work} selected={home === 'work'} onOpen={() => open('work')} />
    </div>
  )
}

/** The narrow rail's version: two icon buttons, the badge on Feed. */
export function HomeRail({ asks, home, open }: { asks: number; home: Home | null; open: (h: Home) => void }) {
  return (
    <>
      {(['feed', 'work'] as const).map((h) => (
        <span key={h} className={`cs-rail-home ${home === h ? 'selected' : ''}`}>
          <IconButton title={TITLES[h]} icon={ICONS[h]} size={36} onClick={() => open(h)} />
          {h === 'feed' && asks > 0 ? <span className="cs-rail-badge"><CountBadge count={asks} size={16} label={`${asks} ${asks === 1 ? 'ask' : 'asks'} waiting`} /></span> : null}
        </span>
      ))}
    </>
  )
}
