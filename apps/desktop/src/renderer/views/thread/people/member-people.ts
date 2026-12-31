// The people of a room as an invited person's app has them, from `myRooms`. Pure, so what an older host sends (no keys,
// photos or sky) is tested without the app.
import type { MyRoom } from '../../../../shared/host-contract.gen.ts'
import { OWNER_LABEL, ownerName, personName, type PersonNames } from '../../../../shared/person-name.ts'
import { ownerNameOf } from '../../../../shared/room-people.ts'

export interface GroupPerson {
  /** What `RoomFaces.face` takes; null for the owner, and for someone an older host sent no key for. */
  person: string | null
  name: string
  you: boolean
  /** "Owner", "Invited by you", "Invited by <owner>". */
  role: string
}

export function memberPeople(room: Pick<MyRoom, 'ownerName' | 'members'>, names: PersonNames): GroupPerson[] {
  const owner = ownerNameOf(room)
  const invited = `Invited by ${ownerName(room.ownerName) ?? OWNER_LABEL}`
  const people: GroupPerson[] = (room.members ?? []).map((m) => ({
    person: m.owner ? null : (m.key ?? null),
    name: m.owner ? (ownerName(m.name) ?? 'The owner') : personName(m.key ?? '', m.name, names),
    you: m.you,
    role: m.owner ? 'Owner' : invited,
  }))
  // A nameless owner has no entry in `members`.
  if (!people.some((p) => p.role === 'Owner')) people.unshift({ person: null, name: ownerName(owner === OWNER_LABEL ? null : owner) ?? 'The owner', you: false, role: 'Owner' })
  return people
}
