import { useState } from 'react'
import type { Entry } from '@shared/models'
import { routineOf } from '@shared/room-routine'
import { Sheet } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { groupRoutinesFor, holderOf, type RoomRoutine } from '../../store/group-routines-store'
import { routineAsKith } from '../routines/group-routine'
import { routineTarget } from '../routines/GroupRoutinesSection'
import { RoutineEditorView } from '../routines/RoutineEditorView'

/**
 * "Routine Reading list" under an agent's message that a group routine's run posted (designer: routines/group-routines,
 * step 3). The owner clicks it to open the routine; for an invited person, and once the routine is gone, it is plain text.
 */
export function RoutineLine({ entry }: { entry: Entry }) {
  const store = useStore()
  const routine = routineOf(entry)
  const [open, setOpen] = useState<{ key: string; routine: RoomRoutine } | null>(null)
  const [gone, setGone] = useState(false)
  if (!routine) return null
  const words = (
    <>
      <b className="routine-line-label">Routine</b> {routine.name}
    </>
  )
  const owner = store.isOwner && !store.myRooms.has(entry.botId)
  if (!owner || gone) return <Text size="footnote" tone="secondary" className="routine-line">{words}</Text>
  const model = groupRoutinesFor(store, entry.botId)
  const find = () => model.routines.find((r) => r.id === routine.id && r.room === entry.botId)
  const show = async () => {
    // The room's routines may not be read yet (its info was never opened): read them once, then look again.
    let found = find()
    if (!found) {
      await model.load()
      found = find()
    }
    if (found) setOpen({ key: crypto.randomUUID(), routine: found })
    else if (model.routinesAvailable !== null) setGone(true)
  }
  const room = store.bots.get(entry.botId)
  return (
    <>
      <button type="button" className="routine-line press" onClick={() => void show()} title="Open the routine">
        <Text size="footnote" tone="secondary">{words}</Text>
      </button>
      {room ? (
        <Sheet open={open !== null} onClose={() => setOpen(null)} width={540}>
          {open ? (
            <RoutineEditorView
              key={open.key}
              botId={holderOf(open.routine) ?? ''}
              routine={routineAsKith(open.routine, store.bots.get(holderOf(open.routine) ?? '')?.name ?? '')}
              saved={() => setOpen(null)}
              group={routineTarget(room, model, open.routine, store)}
            />
          ) : null}
        </Sheet>
      ) : null}
    </>
  )
}
