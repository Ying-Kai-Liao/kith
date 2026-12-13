import { useEffect, useState, type ReactNode } from 'react'
import { asksWaiting } from '@shared/asks'
import { stateLabel, type Peek } from '@shared/handoff-peek'
import { isWorkingIn, type Bot } from '@shared/models'
import { BotAvatar, LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { Block } from '../../blocks/Block'
import type { BlockHost } from '../../blocks/types'
import { useApp } from '../../store/context'
import { asksOf } from '../../store/asks-of'
import type { BotStore } from '../../store/bot-store'
import { useModels } from '../../lib/observable'
import { rowTime } from '../crew/row-time'
import { faceOfBot, resolver } from '../project/agents'
import { HandoffSheet } from '../thread/HandoffSheet'
import { addHandoffs, groupCount, groupEntries, mergeWork, rowState, type HandoffItem, type WorkGroup, type WorkRowItem } from './model'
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

/** How often Work reads the open handoffs again. */
const HANDOFFS_MS = 10_000

/** The owner's open handoffs on each owned computer (`delegationsPeek`), read now and every 10 s. A member's computer gives none. */
function useHandoffs(owned: BotStore[]): HandoffItem[] {
  const [read, setRead] = useState<Map<string, Peek[]>>(new Map())
  const key = owned.map((s) => s.computer.id).join()
  useEffect(() => {
    let alive = true
    const load = async () => {
      const next = new Map<string, Peek[]>()
      for (const s of owned) next.set(s.computer.id, await s.openHandoffs())
      if (alive) setRead(next)
    }
    void load()
    const timer = setInterval(() => void load(), HANDOFFS_MS)
    return () => {
      alive = false
      clearInterval(timer)
    }
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
  return owned.flatMap((s) => (read.get(s.computer.id) ?? []).map((peek) => ({ peek, computerId: s.computer.id })))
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
  /** The receiving agent of a handoff, for its face. */
  handoffBot: (h: HandoffItem) => Bot | undefined
  openHandoff: (h: HandoffItem) => void
  openProject: (project: { id: string; name: string }) => void
  onReview: () => void
}

/** The Work page: the ask strip, then a group per project, a row per topic. Props only, so the gallery draws it without a host. */
export function WorkBody({ groups, loaded, asks, facts, blockHost, openRow, handoffBot, openHandoff, openProject, onReview }: WorkBodyProps) {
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
                {groupEntries(g).map((e) =>
                  e.kind === 'topic' ? (
                    <Row key={`${e.item.computerId}:${e.item.topic.id}`} item={e.item} facts={facts(e.item)} open={openRow} />
                  ) : (
                    <HandoffRow key={`${e.item.computerId}:handoff:${e.item.peek.id}`} item={e.item} bot={handoffBot(e.item)} open={openHandoff} />
                  ),
                )}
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

/** An open handoff, drawn like a topic: its brief's first line as the title, who handed it over in the line. Opens the peek sheet. */
function HandoffRow({ item, bot, open }: { item: HandoffItem; bot?: Bot; open: (h: HandoffItem) => void }) {
  const { peek } = item
  const turn = peek.state === 'needsYou'
  const face = bot ? faceOfBot(bot) : undefined
  const from = `from ${peek.from.agent ?? peek.from.person ?? 'someone'}`
  return (
    <button className="wk-row press" onClick={() => open(item)}>
      <span className="wk-face">{face && bot ? <LiveBot face={face.face} color={face.color} size={40} id={bot.id} animated={false} /> : <i className="wk-blank" />}</span>
      <span className="wk-text">
        <b>{peek.brief?.split('\n')[0] || `Handoff to ${peek.to}`}</b>
        <small className={turn ? 'wk-turn' : undefined}>
          {peek.state === 'working' ? <><i className="wk-live" aria-hidden />{`${peek.to} is working`}</> : turn ? 'Your turn' : stateLabel(peek.state)}
          {` · ${from}`}
        </small>
      </span>
      <span className="wk-side">
        <time>{rowTime(peek.answeredMs ?? peek.startedMs)}</time>
        {turn ? <span className="wk-badge" aria-label="Your turn">1</span> : null}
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

  const handoffs = useHandoffs(owned)
  const [peeking, setPeeking] = useState<HandoffItem | null>(null)
  // The receiving agent is named by id or by name; its folder's project is where the row sits (the key Work groups by).
  const receiver = (h: HandoffItem) => [...(owned.find((s) => s.computer.id === h.computerId)?.bots.values() ?? [])].find((b) => b.id === h.peek.to || b.name === h.peek.to)
  const projectOf = (h: HandoffItem) => {
    const folder = receiver(h)?.folder
    const id = folder?.kind === 'project' ? (folder.project ?? folder.name) : null
    return id ? { id, name: id } : null
  }
  const groups = addHandoffs(
    mergeWork(owned.map((s) => ({ computerId: s.computer.id, sections: s.workProjects.sections }))),
    handoffs.map((h) => ({ ...h, project: projectOf(h) })),
  )
  const loaded = owned.some((s) => s.workProjects.version > 0)
  const storeOf = (id: string) => owned.find((s) => s.computer.id === id)
  const waiting = asksOf(owned)
  const askers = new Map<string, Bot>()
  for (const d of waiting.needsYou) {
    const bot = storeOf(d.target.computerId)?.bots.get(d.target.botId)
    if (bot) askers.set(`${d.target.computerId}/${bot.id}`, bot)
  }
  const asks: WorkAsks = { count: asksWaiting(waiting), names: [...new Set(waiting.needsYou.map((d) => d.botName))], bots: [...askers.values()] }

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

  const peekStore = peeking ? storeOf(peeking.computerId) : undefined
  return (
    <>
      <WorkBody
        groups={groups}
        loaded={loaded}
        asks={asks}
        facts={facts}
        blockHost={{ resolveAgent: resolver(owned), large: false }}
        openRow={openRow}
        handoffBot={receiver}
        openHandoff={setPeeking}
        openProject={(p) => app.openProject(p)}
        onReview={onReview}
      />
      {peekStore ? <HandoffSheet store={peekStore} id={peeking?.peek.id ?? null} onClose={() => setPeeking(null)} /> : null}
    </>
  )
}
