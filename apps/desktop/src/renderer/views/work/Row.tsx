// The topic row Work and the project page both draw, with what it takes from the app: who is on a topic, the arrow
// keys over a page's rows, and the row's skeleton.
import { useEffect, useState, type CSSProperties, type KeyboardEvent } from 'react'
import { isWorkingIn, type Bot } from '@shared/models'
import { LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import type { BotStore } from '../../store/bot-store'
import { faceOfBot, tintOf } from '../project/agents'
import { ago, type Topic } from '../project/model'
import type { RowState } from './model'
import './rows.css'

/** What a row needs of its agents: the face to draw, the names of those at work in the topic now, and their colour. */
export interface RowFacts {
  bot?: Bot
  working: string[]
  tint?: string
}

/** The topic's thread to open in its chat: the ask's own, else the topic itself when it is a thread. */
export const threadOf = (t: Topic) => t.ask?.thread ?? (t.kind === 'thread' ? t.id : null)

/** The colour of an agent's live dot. */
export const rowTint = (bot: Bot) => tintOf(faceOfBot(bot)).a

/** The face is the agent that spoke last among those that still exist; none leaves the face's place empty. */
export function rowFacts(store: BotStore, topic: Topic): RowFacts {
  const bots = topic.agents.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
  const working = bots.filter((b) => isWorkingIn(b, b.id, topic.id) || isWorkingIn(b, b.id, threadOf(topic)))
  return { bot: bots.at(-1), working: working.map((b) => b.name), tint: working.length ? rowTint(working[0]) : undefined }
}

function Line({ state }: { state: RowState }) {
  return (
    <small>
      {state.kind === 'turn' ? <i className="wk-dot" role="img" aria-label="Your turn" /> : null}
      {state.kind === 'working' ? <i className="wk-dot" aria-hidden /> : null}
      {state.kind === 'done' ? <Icon name="checkmark" size={10} weight="bold" className="wk-check" /> : null}
      <em>
        {state.kind === 'working' ? (
          <>
            <span className="wk-who">{state.live}</span>
            {state.line ? ` · ${state.line}` : ''}
          </>
        ) : state.kind === 'done' ? `Done${state.line ? ` · ${state.line}` : ''}` : state.line}
      </em>
    </small>
  )
}

/** Face, title, one state line, time. Nothing else on a row. */
export function Row({ title, bot, tint, state, at, now, onOpen }: {
  title: string
  bot?: Bot
  tint?: string
  state: RowState
  at: number
  now?: number
  onOpen: () => void
}) {
  const face = bot ? faceOfBot(bot) : undefined
  return (
    <button className={`wk-row ${state.kind}`} title={title} data-nav="row" style={tint ? ({ '--tint': tint } as CSSProperties) : undefined} onClick={onOpen}>
      <span className="wk-face">{face && bot ? <LiveBot face={face.face} color={face.color} size={40} id={bot.id} animated={false} /> : null}</span>
      <span className="wk-text">
        <b>{title}</b>
        {state.kind === 'idle' && !state.line ? null : <Line state={state} />}
      </span>
      <time className="wk-side">{ago(at, now)}</time>
    </button>
  )
}

/** The shapes of `n` rows while nothing has answered. */
export function SkeletonRows({ n }: { n: number }) {
  const widths = [[46, 64], [38, 55], [52, 70]]
  return Array.from({ length: n }, (_, i) => (
    <div key={i} className="wk-skel-row">
      <i className="wk-skel face" />
      <span>
        <i className="wk-skel" style={{ height: 11, width: `${widths[i % 3][0]}%` }} />
        <i className="wk-skel" style={{ height: 9, width: `${widths[i % 3][1]}%` }} />
      </span>
      <i className="wk-skel time" />
    </div>
  ))
}

/** How long a read may take before a skeleton shows, so a quick answer never flashes one. */
export const SKELETON_AFTER_MS = 400

/** True once `on` has held for `ms`. */
export function useLate(on: boolean, ms = SKELETON_AFTER_MS): boolean {
  const [late, setLate] = useState(false)
  useEffect(() => {
    if (!on) return setLate(false)
    const timer = setTimeout(() => setLate(true), ms)
    return () => clearTimeout(timer)
  }, [on, ms])
  return on && late
}

/** ↑ ↓ move through a page's headers and rows, → on a header opens its project; Return is the button's own. */
export function arrowNav(e: KeyboardEvent<HTMLElement>) {
  if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-nav]')]
  const i = all.indexOf(document.activeElement as HTMLElement)
  if (i < 0) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    all[Math.min(all.length - 1, Math.max(0, i + (e.key === 'ArrowDown' ? 1 : -1)))].focus()
  } else if (e.key === 'ArrowRight' && all[i].dataset.nav === 'header') {
    e.preventDefault()
    all[i].click()
  }
}
