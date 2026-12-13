import { useEffect, type ReactNode } from 'react'
import { boardWaiting, buildBoard } from '@shared/board'
import { isWorkingIn, type Bot } from '@shared/models'
import { BotAvatar, LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { Block } from '../../blocks/Block'
import type { BlockHost } from '../../blocks/types'
import { useApp } from '../../store/context'
import { botGuestsFor } from '../../store/bot-guests-store'
import type { BotStore } from '../../store/bot-store'
import { useModels } from '../../lib/observable'
import { rowTime } from '../crew/row-time'
import { faceOfBot, resolver } from '../project/agents'
import { groupCount, mergeWork, rowState, type WorkGroup, type WorkRowItem } from './model'
import './work.css'

/** How often Work reads again, besides on a window focus. */
const READ_MS = 30_000

/** The owner's computers' Work, read now, every 30 s and whenever the window gets focus. A host without it keeps what it had. */
function useWorkReads(owned: BotStore[]) {
  const key = owned.map((s) => s.computer.id).join()
  useEffect(() => {
    const read = () => owned.forEach((s) => void s.workProjects.load())
    read()
    const timer = setInterval(read, READ_MS)
    window.addEventListener('focus', read)
    return () => {
      clearInterval(timer)
      window.removeEventListener('focus', read)
    }
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
}

/** What a row needs of its agent: the face to draw and the names of those at work in the topic now. */
export interface RowFacts {
  bot?: Bot
  working: string[]
}

export interface WorkAsks {
  count: number
  /** Who is asking, no repeats. */
  names: string[]
  /** The askers' faces, no repeats; the strip draws the first three. */
  bots?: Bot[]
}

export interface WorkBodyProps {
  groups: WorkGroup[]
  /** False until a computer has answered once, so the empty words don't flash first. */
  loaded: boolean
  asks: WorkAsks
  facts: (item: WorkRowItem) => RowFacts
  blockHost: Omit<BlockHost, 'place'>
  openRow: (item: WorkRowItem) => void
  openProject: (project: { id: string; name: string }) => void
  onReview: () => void
}

/** The Work page: the ask strip, then a group per project, a row per topic. Props only, so the gallery draws it without a host. */
export function WorkBody({ groups, loaded, asks, facts, blockHost, openRow, openProject, onReview }: WorkBodyProps) {
  return (
    <div className="wk-view">
      <div className="wk-scroll">
        <div className="wk-page">
          {asks.count > 0 ? (
            <div className="wk-asks">
              {asks.bots?.length ? (
                <span className="wk-asks-faces">
                  {asks.bots.slice(0, 3).map((b) => <BotAvatar key={b.id} bot={b} size={30} animated={false} />)}
                </span>
              ) : null}
              <span className="wk-asks-text">
                <b>{asks.count === 1 ? '1 ask' : `${asks.count} asks`}</b>
                {asks.names.length ? ` · ${asks.names.slice(0, 4).join(', ')}` : null}
              </span>
              <button className="wk-review press" onClick={onReview}>Review</button>
            </div>
          ) : null}
          {groups.map((g) => (
            <section key={g.project?.id ?? 'none'} className="wk-group">
              <Header group={g} openProject={openProject} />
              {g.glance.length ? (
                <div className="wk-glance">
                  {g.glance.map((b, i) => <Block key={`${b.id}-${i}`} block={b} place="glance" {...blockHost} />)}
                </div>
              ) : null}
              <div className="wk-rows">
                {g.rows.map((item) => <Row key={`${item.computerId}:${item.topic.id}`} item={item} facts={facts(item)} open={openRow} />)}
              </div>
            </section>
          ))}
          {!groups.length && loaded ? <p className="wk-empty">Nothing in Work yet. Topics from the chats appear here.</p> : null}
        </div>
      </div>
    </div>
  )
}

function Header({ group, openProject }: { group: WorkGroup; openProject: WorkBodyProps['openProject'] }): ReactNode {
  const count = groupCount(group)
  const project = group.project
  return (
    <div className="wk-head">
      <h2 className="wk-title">{project ? project.name : 'Not in a project'}</h2>
      {project ? (
        <button className="wk-count press" aria-label={`${project.name}, ${count}`} onClick={() => openProject(project)}>
          {count}
          <Icon name="chevron.right" size={11} />
        </button>
      ) : (
        <span className="wk-count wk-count-plain">{count}</span>
      )}
    </div>
  )
}

function Row({ item, facts, open }: { item: WorkRowItem; facts: RowFacts; open: (item: WorkRowItem) => void }) {
  const { topic } = item
  const state = rowState(topic, facts.working)
  const face = facts.bot ? faceOfBot(facts.bot) : undefined
  return (
    <button className="wk-row press" onClick={() => open(item)}>
      <span className="wk-face">{face ? <LiveBot face={face.face} color={face.color} size={40} id={facts.bot!.id} animated={false} /> : <i className="wk-blank" />}</span>
      <span className="wk-text">
        <b>{topic.title}</b>
        <small className={state.kind === 'turn' ? 'wk-turn' : undefined}>
          {state.kind === 'working' ? <><i className="wk-live" aria-hidden />{state.live}{state.line ? ` · ${state.line}` : ''}</> : null}
          {state.kind === 'turn' ? `Your turn · ${state.line}` : null}
          {state.kind === 'done' ? `Done${state.line ? ` · ${state.line}` : ''}` : null}
          {state.kind === 'idle' ? state.line : null}
        </small>
      </span>
      <span className="wk-side">
        <time>{rowTime(topic.updatedAt)}</time>
        {state.kind === 'turn' ? <span className="wk-badge" aria-label="Your turn">1</span> : null}
      </span>
    </button>
  )
}

/** The topic's thread to open in its chat: the ask's own, else the topic itself when it is a thread. */
const threadOf = (item: WorkRowItem) => item.topic.ask?.thread ?? (item.topic.kind === 'thread' ? item.topic.id : null)

/**
 * Work in the main pane: every owned computer's topics merged by project, the state on each row. A project header
 * opens that project's page; a row opens the topic's chat and thread; Review is the caller's (it goes to the Feed).
 * Joined computers have no Work (an owner-only method), so only owned ones are read.
 */
export function WorkView({ onReview }: { onReview: () => void }) {
  const app = useApp()
  const owned = app.computers.map((c) => app.store(c.id)).filter((s): s is BotStore => !!s && s.isOwner)
  useModels(owned)
  useWorkReads(owned)

  const groups = mergeWork(owned.map((s) => ({ computerId: s.computer.id, sections: s.workProjects.sections })))
  const loaded = owned.some((s) => s.workProjects.version > 0)
  const storeOf = (id: string) => owned.find((s) => s.computer.id === id)
  const board = buildBoard(owned.map((store) => ({
    id: store.computer.id,
    hostName: store.hostName,
    trouble: store.isOffline ? 'unreachable' : store.shownConnection.kind === 'connecting' ? 'catchingUp' : null,
    bots: store.roster,
    entries: store.entries,
    guestPrompts: store.guestPrompts,
    botRequests: botGuestsFor(store).pending,
  })))
  const askers = new Map<string, Bot>()
  for (const d of board.needsYou) {
    const bot = storeOf(d.target.computerId)?.bots.get(d.target.botId)
    if (bot) askers.set(`${d.target.computerId}/${bot.id}`, bot)
  }
  const asks: WorkAsks = { count: boardWaiting(board), names: [...new Set(board.needsYou.map((d) => d.botName))], bots: [...askers.values()] }

  const facts = (item: WorkRowItem): RowFacts => {
    const store = storeOf(item.computerId)
    if (!store) return { working: [] }
    const bots = item.topic.agents.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
    const working = bots.filter((b) => isWorkingIn(b, b.id, item.topic.id) || isWorkingIn(b, b.id, threadOf(item))).map((b) => b.name)
    return { bot: [...bots].reverse()[0], working }
  }
  const openRow = (item: WorkRowItem) => {
    const store = storeOf(item.computerId)
    if (!store) return
    const agents = item.topic.agents
    const botId = item.topic.ask?.chat ?? [...agents].reverse().find((id) => store.bots.has(id)) ?? agents[0]
    if (!botId) return
    app.select({ computerId: store.computer.id, botId })
    store.requestThread(botId, threadOf(item))
  }

  return (
    <WorkBody
      groups={groups}
      loaded={loaded}
      asks={asks}
      facts={facts}
      blockHost={{ resolveAgent: resolver(owned), large: false }}
      openRow={openRow}
      openProject={(p) => app.openProject(p)}
      onReview={onReview}
    />
  )
}
