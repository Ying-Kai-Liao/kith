import { useEffect, useRef, useState } from 'react'
import { isUnsupportedHost } from '@shared/kith-info'
import { IconButton, Switch } from '../../components/Controls'
import { Sheet } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { cadenceWords, lastRunWords, routineTitle, whenWords, type KithRoutine, type KithRoutineListing } from './kith-routines'
import { errorText } from './routine'
import { RoutineEditorView } from './RoutineEditorView'
import './routines.css'

export const UPDATE_KITH = 'Update Kith on your Mac to see and edit routines.'

/** The open editor: on a routine, or (`routine` null) setting up a new one. `id` is one per opening. */
interface EditorTarget {
  id: string
  routine: KithRoutine | null
}

/** The routine list in the details panel: this agent's routines, grouped by agent when more than one has some. A row opens its editor. */
export function RoutinesView({ botId, initialId, onClose }: {
  botId: string
  initialId: string | null
  onClose?: () => void
}) {
  const store = useStore()
  const [listing, setListing] = useState<KithRoutineListing | null>(null)
  const [editing, setEditing] = useState<EditorTarget | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const current = useRef(botId)
  current.current = botId

  const load = async (refresh = false) => {
    const asked = botId
    try {
      const result = await (await store.ready()).kithSchedules(refresh)
      if (current.current !== asked) return
      setListing(result)
      setLoadError(null)
    } catch (e) {
      if (current.current === asked) setLoadError(isUnsupportedHost(e) ? UPDATE_KITH : errorText(e))
    }
  }

  useEffect(() => {
    setListing(null)
    let stopped = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const tick = async () => {
      await load()
      if (!stopped) timer = setTimeout(tick, 5000)
    }
    void tick()
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }, [botId])

  const mine = (listing?.routines ?? []).filter((r) => r.botId === botId && !r.followUp)
  const groups = new Map<string, KithRoutine[]>()
  for (const r of mine) groups.set(r.agent || r.botId, [...(groups.get(r.agent || r.botId) ?? []), r])
  const agentError = listing?.errors[botId] ?? null

  // A routine opened by id (a card's link) waits for the list.
  const opened = useRef<string | null>(null)
  useEffect(() => {
    if (!initialId || opened.current === initialId) return
    const routine = mine.find((r) => r.id === initialId)
    if (!routine) return
    opened.current = initialId
    setEditing({ id: crypto.randomUUID(), routine })
  }, [initialId, listing])

  const action = async (routine: KithRoutine, op: 'pause' | 'resume' | 'run') => {
    if (busy) return
    setBusy(routine.id)
    try {
      const result = await (await store.ready()).kithRoutine(routine.botId, routine.id, op)
      setError(result.error)
      await load(true)
    } catch (e) {
      setError(isUnsupportedHost(e) ? UPDATE_KITH : errorText(e))
    } finally {
      setBusy(null)
    }
  }

  /** The row's second line: its cadence, then when it runs next (while on). */
  const summary = (r: KithRoutine) => {
    const next = r.paused ? 'Paused' : r.nextRun !== null ? `Next ${whenWords(r.nextRun)}` : null
    return [cadenceWords(r), next].filter(Boolean).join(' · ')
  }

  const onSaved = () => {
    setEditing(null)
    void load(true)
  }

  const botName = store.bots.get(botId)?.name ?? 'the agent'
  const lines = (r: KithRoutine) => {
    const last = lastRunWords(r)
    return last ? <Text size="caption" tone={r.lastStatus === 'failed' ? 'danger' : 'secondary'}>Last run: {last}</Text> : null
  }
  return (
    <VStack gap={6} className="routines">
      <div className="sheet-label-row">
        <span className="sheet-label">Routines</span>
        <HStack gap={2}>
          {onClose ? <IconButton title="Close routines" icon="xmark" onClick={onClose} /> : null}
          <IconButton title="Set up a routine" icon="plus" disabled={store.isOffline || !!loadError} onClick={() => setEditing({ id: crypto.randomUUID(), routine: null })} />
        </HStack>
      </div>
      {loadError ? <Text size="caption" tone="danger">{loadError} {loadError === UPDATE_KITH ? null : <button className="sheet-retry" onClick={() => void load(true)}>Retry</button>}</Text> : null}
      {error ? <Text size="caption" tone="danger" className="routines-error">{error}</Text> : null}
      <div className="outlined-card routines-card">
        {mine.length === 0 && !agentError ? (
          <Text as="div" size="callout" tone="secondary" className="routines-empty">
            {listing || loadError ? 'No routines yet. Ask an agent in its chat for one.' : 'Loading routines…'}
          </Text>
        ) : null}
        {agentError ? <Text as="div" size="caption" tone="secondary" className="routines-empty">{botName}'s routines can't be read right now. {agentError}</Text> : null}
        {[...groups].map(([agent, routines]) => (
          <div key={agent}>
            {groups.size > 1 ? <Text as="div" size="caption" tone="secondary" className="routines-group">{agent}</Text> : null}
            {routines.map((routine) => (
              <HStack key={routine.id} gap={12} className="routines-item">
                <button className="routine-row" onClick={() => setEditing({ id: crypto.randomUUID(), routine })}>
                  <Text tone="text">{routineTitle(routine)}</Text>
                  <Text size="caption" tone="secondary">{summary(routine)}</Text>
                  {lines(routine)}
                </button>
                <IconButton title="Run now" icon="play.circle" disabled={!!busy || store.isOffline || routine.lastStatus === 'running'} onClick={() => void action(routine, 'run')} />
                <HStack as="span" align="stretch" aria-label={routineTitle(routine)}>
                  <Switch on={!routine.paused} disabled={!!busy || store.isOffline} onChange={(on) => void action(routine, on ? 'resume' : 'pause')} />
                </HStack>
              </HStack>
            ))}
          </div>
        ))}
        <button className="routines-item routine-ask" disabled={store.isOffline} onClick={() => {
          store.setRoutineDraft(botId, 'I want a routine that ')
          onClose?.()
        }}>
          Ask {botName} for a routine
        </button>
      </div>
      <Sheet open={editing !== null} onClose={() => setEditing(null)} width={540}>
        {editing ? <RoutineEditorView key={editing.id} botId={botId} routine={editing.routine} saved={onSaved} /> : null}
      </Sheet>
    </VStack>
  )
}
