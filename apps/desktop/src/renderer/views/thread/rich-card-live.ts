import { useEffect } from 'react'
import type { Entry } from '@shared/models'
import type { RichCard } from '@shared/rich-card'
import { liveKithJob, type ScheduleLive, type ScheduleOp } from '@shared/schedule-card'
import { useStore } from '../../store/context'
import type { KithInfoStore } from '../../store/kith-info-store'
import { useKithInfo } from '../bots/kith/use-kith'

/** Cards on screen read their job again this often; the host caches kith's answer for 30 s. */
const POLL_MS = 30_000

const kithLoads = new WeakMap<KithInfoStore, number>()
function loadKith(model: KithInfoStore) {
  if (Date.now() - (kithLoads.get(model) ?? 0) < POLL_MS - 5000) return
  kithLoads.set(model, Date.now())
  void model.load()
}

/**
 * The job a Schedule card shows, read live for the owner from `kithInfo` schedules. `live` is undefined while nothing is
 * read, or for anyone else (members get no job state), so the card shows its snapshot; null when the job is gone. `act`
 * is the owner's buttons (null for anyone else); it throws why a call failed, and the card then shows the job read back.
 * An old card of a host-native routine has no job to read: it keeps its snapshot, as text.
 */
export function useLiveSchedule(card: RichCard, entry: Entry): { live: ScheduleLive | null | undefined; act: ((op: ScheduleOp) => Promise<void>) | null } {
  const store = useStore()
  const ref = card.ref ?? {}
  const routine = typeof ref.routine === 'string' ? ref.routine : null
  const agent = typeof ref.agent === 'string' ? ref.agent : null
  const owner = store.isOwner
  const jobBot = owner && agent ? ([...store.bots.values()].find((b) => b.hqAgent === agent)?.id ?? entry.botId) : ''
  const kith = useKithInfo(routine ? '' : jobBot)

  useEffect(() => {
    const read = () => {
      if (kith) loadKith(kith)
    }
    read()
    const timer = setInterval(read, POLL_MS)
    return () => clearInterval(timer)
  }, [kith])

  const id = typeof ref.id === 'string' ? ref.id : null
  if (routine) return { live: undefined, act: null }
  const act = kith && id ? (op: ScheduleOp) => kith.schedule(id, op) : null
  return { live: kith?.info && id ? liveKithJob(kith.info.schedules, id) : undefined, act }
}
