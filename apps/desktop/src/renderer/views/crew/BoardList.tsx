import { useEffect, useState, type ReactNode } from 'react'
import { stateLabel, type Peek } from '@shared/handoff-peek'
import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { needsYouRows, type BoardDecision, type BoardModel, type BoardTarget } from '@shared/board'
import { isGroup, type Bot } from '@shared/models'
import { Icon } from '../../components/Icon'
import { BotAvatar, CountBadge } from '../../components/kith'
import { sameRef, type BotRef } from '../../store/app-model'
import { useApp } from '../../store/context'
import { projectsOf, type ProjectEntry } from '../project/model'
import type { BotStore } from '../../store/bot-store'
import { useModel, useModels } from '../../lib/observable'
import { GuestPromptList } from '../GuestPromptList'
import { pairOf } from '../../components/kith/pair.ts'
import { LimitCard } from '../thread/LimitCard'
import { HandoffSheet } from '../thread/HandoffSheet'

/**
 * The Board in the sidebar: Needs you (a row per thread, with its count), Working, Done today and Where we left off.
 * A row opens the room its thread is in. Only the layout lives here; the sections are `buildBoard`'s.
 */
export function BoardList({ board, selected, bots, stores, open }: {
  board: BoardModel
  selected: BotRef | null
  /** A room's bot, to draw its face; absent for a room this window doesn't know. */
  bots: (t: BoardTarget) => Bot | undefined
  /** The shown computers whose guests' requests are answered in place. */
  stores: BotStore[]
  open: (t: BoardTarget) => void
}) {
  const needs = needsYouRows(board.needsYou)
  const isSelected = (t: BoardTarget) => sameRef(t, selected)
  const empty = !board.needsYou.length && !board.working.length && !board.doneToday.length && !board.leftOff.length
  return (
    <div className="cs-board">
      <Section title="Needs you" count={board.needsYou.length} show={board.needsYou.length > 0}>
        {stores.map((s) => <GuestPrompts key={s.computer.id} store={s} />)}
        {board.needsYou.map((d) => {
          const store = d.limit && stores.find((s) => s.computer.id === d.target.computerId)
          return d.limit && store ? <LimitPrompt key={d.id} store={store} decision={d} bot={bots(d.target)} /> : null
        })}
        {needs.map((n) => (
          <BoardRow key={n.key} bot={bots(n.target)} title={n.title} detail={`your turn · ${n.question}`} ink count={n.count} selected={isSelected(n.target)} onClick={() => open(n.target)} />
        ))}
      </Section>
      <Section title="Working" count={board.working.length} show={board.working.length > 0}>
        {board.working.map((w) => (
          <BoardRow key={w.id} bot={w.bot} title={w.title} detail={w.detail} selected={isSelected(w.target)} onClick={() => open(w.target)} />
        ))}
      </Section>
      {stores.map((s) => <OpenHandoffs key={s.computer.id} store={s} />)}
      <Section title="Done today" count={board.doneToday.length} show={board.doneToday.length > 0}>
        {board.doneToday.map((w) => (
          <BoardRow key={w.id} bot={w.bot} title={w.title} detail={w.detail} selected={isSelected(w.target)} onClick={() => open(w.target)} />
        ))}
      </Section>
      <Section title="Where we left off" count={board.leftOff.length} show={board.leftOff.length > 0}>
        {board.leftOff.map((h) => (
          <BoardRow key={h.id} bot={h.bot} title={h.botName} detail={h.note} selected={isSelected(h.target)} onClick={() => open(h.target)} />
        ))}
      </Section>
      <Projects stores={stores} />
      {empty ? <div className="cs-board-empty">Nothing is waiting on you.</div> : null}
    </div>
  )
}

/** How often the Board reads Work again for its Projects. */
const PROJECTS_MS = 30_000

/** The owner's projects, a row each; one that is bound to a kind reads "Release · 14 of 16 merged". A click opens its page in the main pane. */
export function Projects({ stores }: { stores: BotStore[] }) {
  const app = useApp()
  const owned = stores.filter((s) => s.isOwner)
  useModels(owned)
  const key = owned.map((s) => s.computer.id).join()
  useEffect(() => {
    const read = () => owned.forEach((s) => void s.workProjects.load())
    read()
    const timer = setInterval(read, PROJECTS_MS)
    return () => clearInterval(timer)
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
  const seen = new Set<string>()
  const projects: ProjectEntry[] = []
  for (const s of owned) for (const p of projectsOf(s.workProjects.sections)) if (!seen.has(p.id)) projects.push(p), seen.add(p.id)
  return (
    <Section title="Projects" count={projects.length} show={projects.length > 0}>
      {projects.map((p) => (
        <BoardRow key={p.id} letter={p.name.slice(0, 1).toUpperCase()} title={p.name} detail={p.detail} selected={app.project?.id === p.id} onClick={() => app.openProject({ id: p.id, name: p.name })} />
      ))}
    </Section>
  )
}

/** How often the Board reads the open handoffs again. */
const HANDOFFS_MS = 10_000

/** The owner's open handoffs on one computer (`delegationsPeek`), each opening its peek sheet. A member sees none. */
function OpenHandoffs({ store }: { store: BotStore }) {
  const [peeks, setPeeks] = useState<Peek[]>([])
  const [open, setOpen] = useState<string | null>(null)
  useEffect(() => {
    if (!store.isOwner) return
    let alive = true
    const read = async () => {
      const next = await store.openHandoffs()
      if (alive) setPeeks(next)
    }
    void read()
    const timer = setInterval(() => void read(), HANDOFFS_MS)
    return () => {
      alive = false
      clearInterval(timer)
    }
  }, [store])
  if (!store.isOwner) return null
  return (
    <>
      <Section title="Handoffs" count={peeks.length} show={peeks.length > 0}>
        {peeks.map((p) => (
          <BoardRow key={p.id} icon="arrow.triangle.branch" title={`${p.from.agent ?? p.from.person ?? 'Someone'} → ${p.to}`} detail={`${stateLabel(p.state)} · ${p.brief?.split('\n')[0] ?? 'no brief'}`} ink={p.state === 'needsYou'} selected={false} onClick={() => setOpen(p.id)} />
        ))}
      </Section>
      <HandoffSheet store={store} id={open} onClose={() => setOpen(null)} />
    </>
  )
}

function GuestPrompts({ store }: { store: BotStore }) {
  useModel(store)
  return <GuestPromptList store={store} />
}

/** An agent at its limit with an owner's run waiting: answered here, in the agent's colours. */
function LimitPrompt({ store, decision, bot }: { store: BotStore; decision: BoardDecision; bot?: Bot }) {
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

function Section({ title, count, show, children }: { title: string; count: number; show: boolean; children: ReactNode }) {
  if (!show) return null
  return (
    <section className="cs-section" aria-label={title}>
      <h3 className="cs-section-title">
        <span>{title}</span>
        <span>{count}</span>
      </h3>
      {children}
    </section>
  )
}

function BoardRow({ bot, icon, letter, title, detail, ink = false, count = 0, selected, onClick }: {
  bot?: Bot
  icon?: string
  /** A project's tile: its first character. */
  letter?: string
  title: string
  detail: string
  ink?: boolean
  count?: number
  selected: boolean
  onClick: () => void
}) {
  return (
    <button className={`cs-card ${selected ? 'selected' : ''}`} aria-current={selected || undefined} onClick={onClick}>
      <span className={letter ? 'cs-card-face cs-card-tile' : 'cs-card-face'}>
        {letter ? (
          letter
        ) : bot ? (
          <BotAvatar face={isGroup(bot) ? 'group' : (avatarImage(bot) ?? DEFAULT_IMAGE)} color={bot.avatarColor} id={bot.id} size={24} animated={false} />
        ) : (
          <Icon name={icon ?? 'briefcase'} size={15} color="var(--kith-muted)" />
        )}
      </span>
      <span className="cs-card-text">
        <b>{title}</b>
        <small className={ink ? 'ink' : ''}>{detail}</small>
      </span>
      {count > 0 ? <CountBadge count={count} /> : null}
    </button>
  )
}
