import { useEffect, useMemo, useRef, useState } from 'react'
import type { Entry } from '@shared/models'
import { Spinner } from '../../components/Controls'
import { useStore } from '../../store/context'
import { canStart, failure, newestSeq, offerFor, offerText, readPoint, resolved, saveReadPoint, writingText, type CatchUpState, type Offer } from './catch-up'
import { MarkdownText } from './Markdown'
import './catch-up.css'

/** The line's looks for one state; the room's state machine below feeds it, and the dev gallery shows each. */
export function CatchUpView({ offer, state, total, start }: { offer: Offer; state: CatchUpState; total: number | null; start: () => void }) {
  if (state.kind === 'written') {
    return (
      <div className="catchup-done">
        <div className="catchup-rule">{`Catch-up · ${state.count} messages`}</div>
        <div className="catchup-text"><MarkdownText text={state.text} /></div>
        <div className="catchup-rule">Only you see this</div>
      </div>
    )
  }
  if (state.kind === 'writing') {
    return <div className="catchup-line" role="status"><Spinner size={14} />{writingText(offer, total)}</div>
  }
  if (state.kind === 'failed') {
    // The usage refusal is plain text: another try would be refused the same.
    return state.why ? <div className="catchup-line" role="status">{state.why}</div> : (
      <div className="catchup-line" role="status">
        Couldn’t catch up.
        <button className="catchup-pill press" onClick={start}>Try again</button>
      </div>
    )
  }
  return (
    <div className="catchup-line">
      {offerText(offer)}
      <button className="catchup-pill press" onClick={start}>Catch me up</button>
    </div>
  )
}

/**
 * Under a group room's newest message: "23 new messages · Catch me up" once 10 or more came after where this device last
 * showed the room, then the summary in the same place. The point (per room and stay) is read when the room opens and moves
 * on as the reader follows the newest; the summary lives only in this view, so leaving the room clears it.
 */
export function CatchUp({ botId, entries, following, canLoadOlder }: { botId: string; entries: Entry[]; following: boolean; canLoadOlder: boolean }) {
  const store = useStore()
  const stay = store.myRooms.get(botId)?.stay ?? null
  // Read once when the room opens (or the stay changes): the point then moves on, the offer keeps counting from here.
  const base = useMemo(() => readPoint(localStorage, botId, stay), [botId, stay])
  const newest = newestSeq(entries)
  useEffect(() => {
    if (following && newest > 0 && document.visibilityState === 'visible') saveReadPoint(localStorage, botId, stay, newest)
  }, [botId, stay, newest, following])
  // The newest seq when the room opened: taken once the first page lands, and again if the stay changes.
  const [opened, setOpened] = useState<{ key: string; seq: number } | null>(null)
  const key = `${botId}:${stay}`
  useEffect(() => {
    if (newest > 0 && opened?.key !== key) setOpened({ key, seq: newest })
  }, [key, newest, opened])
  const [state, setState] = useState<CatchUpState | null>({ kind: 'offer' })
  const [total, setTotal] = useState<number | null>(null)
  const alive = useRef(true)
  const busy = useRef(false)
  useEffect(() => {
    alive.current = true
    busy.current = false
    setState({ kind: 'offer' })
    setTotal(null)
    return () => void (alive.current = false)
  }, [botId, stay])
  const offer = offerFor(entries, base, canLoadOlder, opened?.key === key ? opened.seq : null)
  const start = async () => {
    // A double click is one call: the ref answers before the state has re-rendered.
    if (base === null || !state || !canStart(state) || busy.current) return
    busy.current = true
    setState({ kind: 'writing' })
    try {
      const result = await (await store.ready()).catchUp(botId, base)
      if (!alive.current) return
      setTotal(result.total)
      setState(resolved(result))
    } catch (e) {
      if (alive.current) setState(failure(e))
    } finally {
      busy.current = false
    }
  }
  if (!state || (!offer && state.kind === 'offer')) return null
  return <CatchUpView offer={offer ?? { count: 0, partial: false }} state={state} total={total} start={() => void start()} />
}
