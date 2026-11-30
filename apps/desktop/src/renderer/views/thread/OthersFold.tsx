import { useLayoutEffect, useState, type ReactNode } from 'react'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { usePresence } from '../../components/Overlay'
import { useStore } from '../../store/context'
import type { ChatItem } from './flat-chat'
import { lineCopy, runIds, summarize, type Who } from './others-run'
import './others-fold.css'

type OthersItem = Extract<ChatItem, { kind: 'others' }>

/**
 * What others prompted, and the agent's replies to it, as one closed line: the last replying bot's face, who it worked
 * with, how many replies and what about. A click opens the rows in place; asks and failures that need you stay under
 * the line, never inside it.
 */
export function OthersFold({ item, renderRow, focusId }: { item: OthersItem; renderRow: (item: ChatItem) => ReactNode; focusId?: string | null }) {
  const store = useStore()
  const [open, setOpen] = useState(false)
  // A jump to a row inside (search, a notification) opens the line so the row itself can be reached.
  const holdsFocus = !!focusId && runIds(item.run).includes(focusId)
  useLayoutEffect(() => {
    if (holdsFocus) setOpen(true)
  }, [holdsFocus, focusId])
  const presence = usePresence(open, 220)
  const summary = summarize(item.run)
  const name = (w: Who) => {
    switch (w.kind) {
      case 'manager':
        return 'a manager'
      case 'schedule':
        return 'a schedule'
      case 'person':
        return 'a guest'
      default:
        return (w.name && store.bots.get(w.name)?.name) || 'another agent'
    }
  }
  const { lead, rest } = lineCopy(summary, name)
  const bot = store.bots.get(summary.face)
  return (
    <div className="chat-row notice others-run">
      <button className="others-line press" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {bot ? <BotAvatar bot={bot} size={18} animated={false} /> : null}
        <span className="others-text">
          <b>{lead}</b>
          {rest ? <span className="others-rest"> · {rest}</span> : null}
        </span>
        <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.down" size={10} weight="semibold" /></span>
      </button>
      {presence.mounted ? (
        <div className={presence.shown ? 'others-body shown' : 'others-body'} inert={!open}>
          <div className="others-inner">{item.inner.map((r) => <div key={r.id} data-item={r.id}>{renderRow(r)}</div>)}</div>
        </div>
      ) : null}
      {item.needs.map((r) => <div key={r.id} data-item={r.id} className="others-needs">{renderRow(r)}</div>)}
    </div>
  )
}
