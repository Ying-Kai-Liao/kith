// The agents of a room as an invited person's app has them: no bots of their own, only `myRooms`. Each is drawn the
// way the owner sees it; a host from before `avatar` leaves it out, and the picture then goes by the agent's name.
import { normalizeBot, type Bot } from '@shared/models'
import type { MyRoom, MyRoomAgent } from '@shared/host-contract.gen'
import { roomAgentNames } from '@shared/room-people'

const botOf = (a: MyRoomAgent): Bot =>
  normalizeBot({ id: a.id, name: a.name, avatarSource: a.avatar?.source, avatarColor: a.avatar?.color, avatarShape: a.avatar?.shape })

/** The room's agents, in the host's order. A host before `agentList` gives names only. */
export const roomAgentBots = (room: Pick<MyRoom, 'agentList' | 'agents'>): Bot[] =>
  room.agentList?.map(botOf) ?? roomAgentNames(room as MyRoom).map((name) => botOf({ id: name, name }))

/** The agent behind a reply's author id; `name` is what the app calls it, for one no room lists. */
export function roomAgentBot(rooms: Iterable<Pick<MyRoom, 'agentList'>>, id: string, name: string): Bot {
  for (const r of rooms) {
    const hit = r.agentList?.find((a) => a.id === id)
    if (hit) return botOf(hit)
  }
  return botOf({ id, name })
}
