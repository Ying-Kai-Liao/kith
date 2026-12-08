import { useEffect, useMemo, useRef, useState } from 'react'
import { isUnsupportedHost, type KithFollowUp } from '@shared/kith-info'
import { clock, FOLLOW_UPS_FOOTER, groupFollowUps, isHeld, PendingCancels, shownAt, stateLine, tileLabel } from '@shared/follow-ups'
import { BotAvatar } from '../../components/Avatar'
import { AnchoredMenu, useContextMenu, type MenuItem } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import type { KithRoutineListing } from './kith-routines'
import './follow-ups.css'

/** How often the section reads the list again: a follow-up fires or ends while the panel is open. */
const REFRESH_MS = 15_000

/** The Follow-ups section of an agent's details, above Routines: what the agent set for itself, with who, why and when.
 *  Each can be cancelled; the cancel waits 5 s for an Undo and only then asks the host. Hidden when there is nothing. */
export function FollowUpsSection({ botId }: { botId: string }) {
  const store = useStore()
  const [listing, setListing] = useState<Pick<KithRoutineListing, 'routines' | 'followUpsEnded'> | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [, tick] = useState(0)
  const current = useRef(botId)
  current.current = botId

  const load = async (refresh = false) => {
    const asked = botId
    try {
      const result = await (await store.ready()).kithSchedules(refresh)
      if (current.current === asked) setListing(result)
    } catch (e) {
      // A host before follow-ups, or one that can't list: nothing to show here (Routines already says why).
      if (!isUnsupportedHost(e) && current.current === asked) setListing(null)
    }
  }

  const send = async (f: KithFollowUp) => {
    try {
      const result = await (await store.ready()).kithRoutine(botId, f.jobId, 'remove')
      if (result.error) {
        setError(result.error)
        pending.failed(f.id)
      } else setError(null)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      pending.failed(f.id)
    }
    await load(true)
  }
  const sendRef = useRef(send)
  sendRef.current = send
  const pending = useMemo(() => new PendingCancels((f) => sendRef.current(f), () => tick((n) => n + 1)), [])

  useEffect(() => {
    setListing(null)
    let stopped = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const run = async () => {
      await load()
      if (!stopped) timer = setTimeout(run, REFRESH_MS)
    }
    void run()
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }, [botId])

  const { coming, earlier } = groupFollowUps(listing?.routines ?? [], listing?.followUpsEnded ?? [], botId)
  // Leaving the panel commits the cancels still waiting for their Undo.
  const comingRef = useRef(coming)
  comingRef.current = coming
  useEffect(() => () => pending.flush(comingRef.current), [pending])

  if (coming.length === 0 && earlier.length === 0) return null
  return (
    <VStack gap={6} className="follow-ups">
      <div className="sheet-label-row">
        <span className="sheet-label">Follow-ups</span>
        {coming.length ? <Text size="caption" tone="secondary">{coming.length} coming</Text> : null}
      </div>
      {error ? <Text size="caption" tone="danger" className="routines-error">{error}</Text> : null}
      <div className="outlined-card routines-card">
        {coming.map((f) => (
          <FollowUpRow key={f.id} f={f} botId={botId} cancelling={pending.has(f.id)} cancel={() => pending.start(f)} undo={() => pending.undo(f.id)} />
        ))}
        {earlier.length ? <Text as="div" size="caption" tone="secondary" className="follow-ups-earlier">Earlier today</Text> : null}
        {earlier.map((f) => <FollowUpRow key={f.id} f={f} botId={botId} />)}
      </div>
      <Text size="caption" tone="tertiary" className="follow-ups-footer">{FOLLOW_UPS_FOOTER}</Text>
    </VStack>
  )
}

function FollowUpRow({ f, botId, cancelling = false, cancel, undo }: {
  f: KithFollowUp
  botId: string
  /** Cancelled, waiting out its 5 s Undo. */
  cancelling?: boolean
  cancel?: () => void
  undo?: () => void
}) {
  const store = useStore()
  const menu = useContextMenu()
  const bot = store.bots.get(botId)
  const ended = f.state !== 'coming'
  const struck = cancelling || f.state === 'cancelled'
  const at = shownAt(f)
  const tile = tileLabel(at)
  const line = cancelling ? `Cancelled by you ${clock(Date.now())}` : stateLine(f)
  const canCancel = !ended && !cancelling && !store.isOffline && !!cancel
  const source = f.source

  // The chat opens; centring and flashing the message needs a jump the Mac chat doesn't have yet (the iOS side has one).
  const open = () => { if (source) store.setSelection(source.chat) }
  const items: MenuItem[] = [
    ...(source ? [{ title: 'Open message', icon: 'bubble.left', action: open }] : []),
    ...(canCancel ? [{ title: 'Cancel follow-up', icon: 'xmark', destructive: true, action: cancel! }] : []),
  ]

  return (
    <HStack gap={12} className={`follow-up-row${ended || cancelling ? ' ended' : ''}`} onContextMenu={items.length ? menu.onContextMenu : undefined}>
      <button className="follow-up-open" disabled={!source} onClick={open}>
        <span className={`follow-up-tile${isHeld(f) ? ' held' : ''}${ended || cancelling ? ' muted' : ''}`} aria-hidden="true">
          <span className="follow-up-day">{tile.day}</span>
          <span className="follow-up-time">{tile.time}</span>
          {bot ? <span className="follow-up-face"><BotAvatar bot={bot} size={19} animated={false} /></span> : null}
        </span>
        <VStack gap={1} grow className="follow-up-text">
          <Text className={struck ? 'follow-up-struck' : undefined} tone="text" truncate>{f.reason}</Text>
          {line ? <Text size="caption" tone="secondary" truncate>{line}</Text> : null}
        </VStack>
      </button>
      {cancelling ? <button className="follow-up-pill" onClick={undo}>Undo</button> : null}
      {canCancel ? <button className="follow-up-pill follow-up-cancel" title="Cancel follow-up" aria-label="Cancel follow-up" onClick={cancel}>Cancel</button> : null}
      {items.length ? <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={() => items} /> : null}
    </HStack>
  )
}
