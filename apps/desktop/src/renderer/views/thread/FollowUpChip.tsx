import { useEffect, useRef, useState } from 'react'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'
import { useKithInfo } from '../bots/kith/use-kith'
import type { KithInfoStore } from '../../store/kith-info-store'
import { chipsByEntry, chipTap, chipText, followUpOfReply, replyLineText, type ChipFollowUp } from './follow-up-chip'
import './follow-up-chip.css'

/** Every follow-up kith lists for the agent: the live ones on their jobs, and today's ended ones. */
function followUpsOf(store: KithInfoStore | null): ChipFollowUp[] {
  const info = store?.info
  if (!info) return []
  return [...info.schedules.flatMap((s) => (s.followUp ? [s.followUp] : [])), ...info.followUpsEnded]
}

/** Scrolls to a message in the chat and flashes it; false (and nothing done) when it is not loaded in the scrollback. */
export function jumpToEntry(id: string): boolean {
  const row = document.querySelector(`[data-item="${CSS.escape(id)}"]`)
  if (!row) return false
  row.scrollIntoView({ block: 'center', behavior: 'smooth' })
  row.classList.add('follow-up-flash')
  setTimeout(() => row.classList.remove('follow-up-flash'), 1400)
  return true
}

/** The chips under the message that made a promise, one per follow-up tied to it. */
export function FollowUpChips({ entry }: { entry: Entry }) {
  const kith = useKithInfo(entry.botId)
  const mine = chipsByEntry(followUpsOf(kith)).get(entry.id)
  if (!kith || !mine) return null
  return (
    <div className="follow-up-chips">
      {mine.map((f) => <Chip key={f.id} followUp={f} kith={kith} />)}
    </div>
  )
}

function Chip({ followUp, kith }: { followUp: ChipFollowUp; kith: KithInfoStore }) {
  const [point, setPoint] = useState<{ x: number; y: number } | null>(null)
  const cancelling = useRef(false)
  const tap = chipTap(followUp)
  const label = `Follow-up ${chipText(followUp)}`
  const cancel = () => {
    // One remove per follow-up, however often it is tapped.
    if (cancelling.current) return
    cancelling.current = true
    kith.schedule(followUp.jobId, 'remove').catch(() => {}).finally(() => { cancelling.current = false })
  }
  const items = (): MenuItem[] => [{ title: 'Cancel follow-up', icon: 'xmark', destructive: true, action: cancel }]
  const onClick = (e: React.MouseEvent) => {
    if (tap === 'menu') setPoint({ x: e.clientX, y: e.clientY })
    else if (tap === 'reply' && followUp.reply) jumpToEntry(followUp.reply.entry)
  }
  const body = (
    <>
      <Icon name="clock" size={13} />
      <span className="follow-up-name">Follow-up</span>
      <span className="follow-up-time">{chipText(followUp)}</span>
    </>
  )
  return (
    <>
      {tap ? (
        <button className={`follow-up-chip ${followUp.state}`} aria-label={label} onClick={onClick}>{body}</button>
      ) : (
        <span className={`follow-up-chip ${followUp.state}`} aria-label={label}>{body}</span>
      )}
      <AnchoredMenu open={point !== null} onClose={() => setPoint(null)} point={point} items={items} />
    </>
  )
}

/** The follow-up line a fired reply opens with: the promise quoted; a tap goes to the message that made it. */
export function FollowUpReplyLine({ entry }: { entry: Entry }) {
  const mark = entry.data.followUp
  const kith = useKithInfo(entry.botId)
  const all = followUpsOf(kith)
  const found = followUpOfReply(all, entry.id, mark)
  // A reply that arrived before the listing knew the follow-up ended: read the listing once more.
  const reread = useRef(false)
  useEffect(() => {
    if (kith && mark && !found && kith.loaded && !reread.current) {
      reread.current = true
      void kith.load(true)
    }
  }, [kith, mark, found])
  if (!found && !mark) return null
  const text = found ? replyLineText(found, mark?.quote) : (mark?.quote ?? '')
  const from = found?.source?.entry ?? null
  if (!text) return null
  return (
    <button className="follow-up-line" disabled={!from} onClick={() => from && jumpToEntry(from)}>
      <Icon name="clock" size={13} />
      <span className="follow-up-name">Follow-up</span>
      <span className="follow-up-quote">{`“${text}”`}</span>
    </button>
  )
}
