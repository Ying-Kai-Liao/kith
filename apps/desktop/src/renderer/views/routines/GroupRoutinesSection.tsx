import { useEffect, useState } from 'react'
import type { Bot } from '@shared/models'
import { Sheet } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { VStack } from '../../components/Stack'
import { useModel } from '../../lib/observable'
import { groupRoutinesFor, holderOf, routineLine, type GroupRoutinesModel, type RoomRoutine } from '../../store/group-routines-store'
import type { BotStore } from '../../store/bot-store'
import { useStore } from '../../store/context'
import { routineAsKith, type GroupRoutineTarget } from './group-routine'
import { RoutineEditorView } from './RoutineEditorView'
import './routines.css'

const POLL_MS = 15_000

/** The room's roles and routines, kept fresh while its info is open. Null for anyone but the owner. */
export function useGroupRoutines(room: string): GroupRoutinesModel | null {
  const store = useStore()
  const model = store.isOwner ? groupRoutinesFor(store, room) : null
  useModel(model)
  useEffect(() => {
    if (!model) return
    void model.load()
    const timer = setInterval(() => void model.load(), POLL_MS)
    return () => clearInterval(timer)
  }, [model])
  return model
}

/** A group's Routines in its info, after Agents: the rows used everywhere, and Add a routine. Hidden while the host cannot run them. */
export function GroupRoutinesSection({ group, model }: { group: Bot; model: GroupRoutinesModel }) {
  const store = useStore()
  const [editing, setEditing] = useState<{ id: string; routine: RoomRoutine | null } | null>(null)
  if (model.routinesAvailable !== true) return null
  return (
    <div className="group-routines">
      <div className="details-members-head">
        <Text size="caption" weight="semibold" tone="secondary">ROUTINES</Text>
        {model.routines.length ? <Text size="caption" tone="secondary">{model.routines.length}</Text> : null}
      </div>
      {model.routines.map((r) => (
        <button key={r.id} className="member-row press group-routine-row" onClick={() => setEditing({ id: crypto.randomUUID(), routine: r })}>
          <Text as="span" size="caption" tone="secondary" className="group-routine-when">{whenBadge(r)}</Text>
          <VStack as="span" gap={1} grow>
            <span className="member-name">{r.name}</span>
            <Text size="compactSecondary" tone={holderOf(r) ? 'secondary' : 'attention'}>{routineLine(r, model.roles)}</Text>
          </VStack>
        </button>
      ))}
      <button className="member-row press" disabled={store.isOffline} onClick={() => setEditing({ id: crypto.randomUUID(), routine: null })}>
        <Text tone="secondary" className="member-name">Add a routine</Text>
      </button>
      {model.error ? <Text size="caption" tone="danger" className="routines-error">{model.error}</Text> : null}
      <Sheet open={editing !== null} onClose={() => setEditing(null)} width={540}>
        {editing ? (
          <RoutineEditorView
            key={editing.id}
            botId={editing.routine ? holderOf(editing.routine) ?? '' : ''}
            routine={editing.routine ? routineAsKith(editing.routine, store.bots.get(holderOf(editing.routine) ?? '')?.name ?? '') : null}
            saved={() => setEditing(null)}
            group={routineTarget(group, model, editing.routine, store)}
          />
        ) : null}
      </Sheet>
    </div>
  )
}

/** The row's when: the next run's day and time ("Fri 17:00"), "Paused", or a dash when it will not fire again. */
function whenBadge(r: RoomRoutine): string {
  if (r.paused) return 'Paused'
  if (r.nextAt == null) return '–'
  const d = new Date(r.nextAt)
  return `${d.toLocaleDateString(undefined, { weekday: 'short' })} ${d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hour12: false })}`
}

/** What the editor needs for this group (a plain function: the Sheet builds it when open). The chat's routine line opens it too. */
export function routineTarget(group: Bot, model: GroupRoutinesModel, routine: RoomRoutine | null, store: BotStore): GroupRoutineTarget {
  return {
    model,
    room: group.id,
    roomName: group.name,
    agents: store.members(group).filter((b) => b.hqAgent),
    routine,
    agentName: (id) => store.bots.get(id)?.name ?? null,
    postsLine: `Posts in ${group.name}, where the people in it see the result.`,
  }
}
