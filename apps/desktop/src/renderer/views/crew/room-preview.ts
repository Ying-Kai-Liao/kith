// The last-message line of a group with people: "Ines: …", by first name. An invited person's host sends their rooms no
// preview, so it is made here from the messages; the owner's host names the sender in full, so it is shortened. Pure.
import type { MyRoom } from '../../../shared/host-contract.gen.ts'
import type { Entry } from '../../../shared/models.ts'
import { ownerName, shownName, UNNAMED_PERSON } from '../../../shared/person-name.ts'
import { isOwnMessage, isUnsent, UNSENT_TEXT } from '../../../shared/room-unsend.ts'

/** The first word of a name; the words for nobody stay whole. */
const first = (name: string) => (name === UNNAMED_PERSON || name === 'The owner' ? name : name.trim().split(/\s+/)[0]!)

/** The newest thing said in an invited person's room, or null when nothing was (join and leave lines are not said). */
export function memberPreview(entries: readonly Entry[], room: Pick<MyRoom, 'members' | 'ownerName' | 'agentList'>): string | null {
  const last = entries.findLast((e) => e.kind === 'user' || (e.kind === 'agent' && e.data.final))
  if (!last) return null
  const said = isUnsent(last) ? UNSENT_TEXT : last.data.text || last.data.attachments?.map((a) => a.name).join(', ') || ''
  if (last.kind === 'agent') return `${room.agentList?.find((a) => a.id === last.data.author)?.name ?? 'An agent'}: ${said}`
  const sender = last.data.sender
  if (!sender?.botId && isOwnMessage(last, true)) return isUnsent(last) ? UNSENT_TEXT : `You: ${said}`
  if (sender?.botId) return `${sender.name ?? 'Bot'}: ${said}`
  // The host names no sender for the owner's message.
  const name = sender?.person
    ? shownName(room.members?.find((m) => m.key === sender.person)?.name ?? sender.name)
    : (ownerName(room.ownerName) ?? 'The owner')
  return `${first(name)}: ${said}`
}

/** `line` with a leading full name of one of `others` cut to the first name. */
export function shortSender(line: string, others: readonly string[]): string {
  const name = others.find((n) => line.startsWith(`${n}: `))
  return name ? `${first(name)}${line.slice(name.length)}` : line
}
