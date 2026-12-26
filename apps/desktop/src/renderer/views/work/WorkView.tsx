import { useEffect, useState, type ReactNode } from 'react'
import { asksWaiting } from '@shared/asks'
import type { Peek } from '@shared/handoff-peek'
import type { Bot } from '@shared/models'
import { CrewPortrait, LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { Block } from '../../blocks/Block'
import type { BlockHost } from '../../blocks/types'
import { useApp } from '../../store/context'
import { asksOf } from '../../store/asks-of'
import type { BotStore } from '../../store/bot-store'
import { useModels } from '../../lib/observable'
import { computerSymbol } from '../ComputerBadge'
import { faceOfBot, resolver } from '../project/agents'
import { clockWord, topicCount } from '../project/model'
import { HandoffSheet } from '../thread/HandoffSheet'
import { arrowNav, Row, rowFacts, rowTint, SkeletonRows, threadOf, useLate, type RowFacts } from './Row'
import {
  addHandoffs, handoffAt, handoffState, handoffTitle, mergeWork, nameList, notShownWords, rowState, workBoard, workPhase,
  type BoardGroup, type ComputerRead, type HandoffItem, type WorkRowItem,
} from './model'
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

export interface WorkAsks {
  count: number
  /** Who is asking, no repeats. */
  names: string[]
  /** The askers' faces, no repeats; the strip draws the first three. */
  bots?: Bot[]
}

export interface WorkBodyProps {
  board: BoardGroup[]
  /** The owned computers' last reads: they say loading, empty, down and which computer didn't answer. */
  reads: ComputerRead[]
  /** The footer's words; null draws none. */
  notShown: string | null
  asks: WorkAsks
  now: number
  facts: (item: WorkRowItem) => RowFacts
  blockHost: Omit<BlockHost, 'place'>
  openRow: (item: WorkRowItem) => void
  /** The receiving agent of a handoff, for its face. */
  handoffBot: (h: HandoffItem) => Bot | undefined
  openHandoff: (h: HandoffItem) => void
  openProject: (project: { id: string; name: string }) => void
  onReview: () => void
  /** Reads the computers that didn't answer again. */
  onRetry: () => void
  /** "Ask an agent": the sidebar's Find or ask box. */
  onAsk: () => void
}

/** The Work page: the ask strip, then a group per project, a row per topic. Props only, so the gallery draws it without a host. */
export function WorkBody(props: WorkBodyProps) {
  const { board, reads, notShown, asks, now, onRetry, onAsk } = props
  const phase = workPhase(reads, board.length)
  const late = useLate(phase === 'loading')
  const failed = reads.filter((r) => r.failed)
  const footer = notShown ? <p className="wk-foot">{notShown}</p> : null

  if (phase === 'down') {
    return (
      <div className="wk-view">
        <div className="wk-drag drag" />
        <div className="wk-center" role="status">
          <span className="wk-center-icon"><Icon name={computerSymbol(failed[0]?.device)} size={26} /></span>
          <h3>{failed.length > 1 ? "Your computers didn't answer" : `${failed[0]?.name} didn't answer`}</h3>
          <p>{`Kith keeps trying. Your topics show here when ${failed.length > 1 ? "they're" : "it's"} back.`}</p>
          <button className="wk-btn soft press" onClick={onRetry}>Try again</button>
        </div>
      </div>
    )
  }

  const notices = failed.map((r) => (
    <div key={r.id} className="wk-notice" role="status">
      <span className="wk-notice-icon"><Icon name={computerSymbol(r.device)} size={17} /></span>
      <div>
        <b>{`${r.name} didn't answer`}</b>
        <small>{r.readAt ? `Showing its topics from ${clockWord(r.readAt, now)}` : "Its topics show here when it's back."}</small>
      </div>
      <button className="wk-btn soft press" onClick={onRetry}>Try again</button>
    </div>
  ))
  const strip = asks.count > 0 ? <AskStrip asks={asks} onReview={props.onReview} /> : null

  if (phase === 'empty' && !strip && !failed.length) {
    return (
      <div className="wk-view">
        <div className="wk-drag drag" />
        <div className="wk-center">
          <Empty onAsk={onAsk} footer={footer} />
        </div>
      </div>
    )
  }

  return (
    <div className="wk-view">
      <div className="wk-drag drag" />
      <div className="wk-scroll" onKeyDown={arrowNav}>
        <div className="wk-page">
          {strip}
          {notices}
          {board.map((g) => <Group key={g.project?.id ?? 'none'} group={g} {...props} />)}
          {phase === 'empty' ? <div className="wk-group wk-center"><Empty onAsk={onAsk} footer={null} /></div> : null}
          {late ? <Skeleton /> : null}
          {phase === 'loading' ? null : footer}
        </div>
      </div>
    </div>
  )
}

function AskStrip({ asks, onReview }: { asks: WorkAsks; onReview: () => void }) {
  return (
    <div className="wk-asks">
      {asks.bots?.length ? (
        <span className="wk-asks-faces">
          {asks.bots.slice(0, 3).map((b) => {
            const face = faceOfBot(b)
            return <span key={b.id}><LiveBot face={face.face} color={face.color} size={24} id={b.id} animated={false} /></span>
          })}
        </span>
      ) : null}
      <span className="wk-asks-text">
        <b>{asks.count === 1 ? '1 ask waiting' : `${asks.count} asks waiting`}</b>
        {asks.names.length ? <span className="wk-asks-names">{` · ${nameList(asks.names)}`}</span> : null}
      </span>
      <button className="wk-btn fill press" onClick={onReview}>Review</button>
    </div>
  )
}

const EMPTY_FACES = ['designer', 'coder', 'personal']

function Empty({ onAsk, footer }: { onAsk: () => void; footer: ReactNode }) {
  return (
    <>
      <span className="wk-center-faces" aria-hidden>
        {EMPTY_FACES.map((name) => <CrewPortrait key={name} image={{ kind: 'crew', name }} size={48} />)}
      </span>
      <h3>No work yet</h3>
      <p>Start something with an agent and it shows up here, by project.</p>
      <button className="wk-btn soft press" onClick={onAsk}>Ask an agent</button>
      {footer}
    </>
  )
}

/** Two groups' worth of row shapes, while no computer has answered. */
function Skeleton() {
  return (
    <div aria-busy aria-label="Loading">
      {[{ n: 3, title: 72 }, { n: 2, title: 118 }].map((g) => (
        <section key={g.n} className="wk-group">
          <i className="wk-skel wk-skel-title" style={{ width: g.title }} />
          <SkeletonRows n={g.n} />
        </section>
      ))}
    </div>
  )
}

function Group({ group, now, facts, blockHost, openRow, handoffBot, openHandoff, openProject }: { group: BoardGroup } & WorkBodyProps) {
  const project = group.project
  const count = topicCount(group.count)
  return (
    <section className="wk-group">
      {project ? (
        <h2 className="wk-h">
          <button className="wk-head" data-nav="header" aria-label={`${project.name}, ${count}`} onClick={() => openProject(project)}>
            <span className="wk-title">{project.name}</span>
            <span className="wk-count">
              {count}
              <Icon name="chevron.right" size={10} weight="semibold" />
            </span>
          </button>
        </h2>
      ) : (
        <div className="wk-head plain">
          <h2 className="wk-title">Not in a project</h2>
          <span className="wk-count">{count}</span>
        </div>
      )}
      {group.glance.length ? (
        <div className="wk-glance">
          {group.glance.map((b, i) => <Block key={`${b.id}-${i}`} block={b} place="glance" {...blockHost} />)}
        </div>
      ) : null}
      <div className="wk-rows">
        {group.entries.map((e) => {
          if (e.kind === 'topic') {
            const f = facts(e.item)
            const { topic } = e.item
            return (
              <Row key={`${e.item.computerId}:${topic.id}`} title={topic.title} bot={f.bot} tint={f.tint} state={rowState(topic, f.working, now)}
                at={topic.updatedAt} now={now} onOpen={() => openRow(e.item)} />
            )
          }
          const { peek } = e.item
          const bot = handoffBot(e.item)
          const name = bot?.name ?? peek.to
          return (
            <Row key={`${e.item.computerId}:handoff:${peek.id}`} title={handoffTitle(peek, name)} bot={bot} tint={bot ? rowTint(bot) : undefined}
              state={handoffState(peek, name)} at={handoffAt(peek)} now={now} onOpen={() => openHandoff(e.item)} />
          )
        })}
      </div>
    </section>
  )
}

/**
 * Work in the main pane: every owned computer's topics merged by project, the state on each row. A project header
 * opens that project's page; a row opens the topic's chat and thread; Review is the caller's (it goes to the Feed).
 * Joined computers have no Work (an owner-only method), so only owned ones are read.
 */
export function WorkView({ onReview, onAsk }: { onReview: () => void; onAsk: () => void }) {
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
  const now = Date.now()
  const board = workBoard(
    addHandoffs(
      mergeWork(owned.map((s) => ({ computerId: s.computer.id, sections: s.workProjects.sections }))),
      handoffs.map((h) => ({ ...h, project: projectOf(h) })),
    ),
    now,
  )
  const reads: ComputerRead[] = owned.map((s) => ({
    id: s.computer.id,
    name: s.hostName,
    device: s.computer.device,
    answered: s.workProjects.answered,
    failed: s.workProjects.failed,
    readAt: s.workProjects.readAt,
  }))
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
    return store ? rowFacts(store, item.topic) : { working: [] }
  }
  const openRow = (item: WorkRowItem) => {
    const store = storeOf(item.computerId)
    if (!store) return
    const agents = item.topic.agents
    const botId = item.topic.ask?.chat ?? [...agents].reverse().find((id) => store.bots.has(id)) ?? agents[0]
    if (!botId) return
    app.select({ computerId: store.computer.id, botId })
    store.requestThread(botId, threadOf(item.topic))
  }

  const peekStore = peeking ? storeOf(peeking.computerId) : undefined
  return (
    <>
      <WorkBody
        board={board}
        reads={reads}
        notShown={notShownWords(owned.map((s) => s.workProjects.counts))}
        asks={asks}
        now={now}
        facts={facts}
        blockHost={{ resolveAgent: resolver(owned), large: false }}
        openRow={openRow}
        handoffBot={receiver}
        openHandoff={setPeeking}
        openProject={(p) => app.openProject(p)}
        onReview={onReview}
        onRetry={() => owned.filter((s) => s.workProjects.failed).forEach((s) => void s.workProjects.load())}
        onAsk={onAsk}
      />
      {peekStore ? <HandoffSheet store={peekStore} id={peeking?.peek.id ?? null} onClose={() => setPeeking(null)} /> : null}
    </>
  )
}
