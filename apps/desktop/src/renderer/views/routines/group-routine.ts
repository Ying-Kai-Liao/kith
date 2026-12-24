// A group's routine in the agent routine's shapes, so its sheet and page reuse the agent's When and Do parts. The routine
// belongs to a role: `botId` is whoever holds it now ('' when nobody does).

import type { Bot } from '@shared/models'
import type { GroupRoutinesModel, RoomRoutine } from '../../store/group-routines-store'
import { parseKithRoutine, type KithRoutine } from './kith-routines'

export function routineAsKith(r: RoomRoutine, agentName = ''): KithRoutine {
  const last = r.lastRun
  // The id is always set, so the parse cannot refuse it.
  return parseKithRoutine({
    id: r.id,
    botId: r.holder ?? '',
    agent: agentName,
    name: r.name,
    task: r.task,
    cron: r.schedule.cron,
    trigger: r.schedule.trigger,
    tz: r.schedule.tz,
    paused: r.paused,
    last_run: last?.at,
    last_status: last?.state,
    next_run: r.nextAt,
  })!
}

/** What the editor needs to make or change a group's routine. */
export interface GroupRoutineTarget {
  model: GroupRoutinesModel
  room: string
  roomName: string
  /** The group's agents, who can hold a role. */
  agents: Bot[]
  /** The routine being edited, null for a new one. */
  routine: RoomRoutine | null
  /** The role a new routine starts on. */
  role?: string
  /** The agent's name for a run's line (null when the agent is gone). */
  agentName: (id: string) => string | null
  /** The editor's last line: where it posts and who sees it. */
  postsLine: string
}
