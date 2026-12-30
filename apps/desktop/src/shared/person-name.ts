// The one rule for what a person is called: messages, join and leave lines, people lists, the home row, "hidden from"
// markers, topic cards, invite rows, cards and limits all ask here, so no view can fall back to a word of its own or
// show an id. The host decides which name each viewer gets (serve/host/src/chat/names.rs); this only refuses what is
// not a name and looks up the current one for a line that carries an old one. Pure.
import type { MyRoom } from './host-contract.gen.ts'

/** What a person nobody can name is called; the host's own word. */
export const UNNAMED_PERSON = 'A guest'

/** The other side of a one-to-one chat with no name: they may be the owner who invited you, so never "A guest". A title or list entry only, never inside a sentence. */
export const NO_NAME = 'No name yet'

/** Ids a host before names may send where a name belongs: a generated person id, a cloud or account id. */
const AN_ID = /^(guest-[0-9a-f]{4,}|p_[\w-]+|user_[A-Za-z0-9]{8,})$/

/** `name` when it can be shown as a person's: not blank, not a generated id, and nothing with an "@" (an address is not a name). */
export function readableName(name: unknown): string | null {
  const said = typeof name === 'string' ? name.trim() : ''
  return said && !said.includes('@') && !AN_ID.test(said) ? said : null
}

/** A name already looked up, else the word for nobody. */
export const shownName = (name: unknown): string => readableName(name) ?? UNNAMED_PERSON

/** What a person calls the owner of a computer when no name of theirs is known. The owner is never "A guest". */
export const OWNER_LABEL = 'the owner'

/** The owner's own name when one was sent; null for the word for nobody too. */
export function ownerName(name: unknown): string | null {
  const said = readableName(name)
  return said === UNNAMED_PERSON ? null : said
}

/**
 * The other side of a person chat. Never made from their email: each side of an invite is given the other's address.
 * A contact the cloud ended itself, with no name left, deleted their account. Worked out each time it is shown, so a name
 * that arrives later is used on old lines too.
 */
export const contactName = (c: { other: { name?: string | null }; endedBy?: string | null }): string =>
  ownerName(c.other.name) ?? (c.endedBy === 'system' ? 'Deleted account' : NO_NAME)

export interface PersonNames {
  /** The name this window has for a person now, if any. */
  known: (person: string) => string | undefined
  owner: string
}

/**
 * What to call the person behind `person` (a room key for an invited person, an id for the owner): the name looked up,
 * else the one sent on the line, else "A guest". A lookup that only says "A guest" found no name. `person` null is the owner as an invited person sees them. A host before
 * names sends the id as the name, so a sent name equal to `person` is no name.
 */
export function personName(person: string | null, sent: string | undefined, names: PersonNames): string {
  if (person === null) return names.owner === OWNER_LABEL ? 'The owner' : names.owner
  const known = readableName(names.known(person))
  if (known && known !== UNNAMED_PERSON) return known
  const said = readableName(sent)
  return said && said !== person ? said : UNNAMED_PERSON
}

/**
 * The lookup `PersonNames.known` uses: an invited person's rooms by the member's key, then the owner's People list by
 * id. A host before keys matches neither for a member, and the line's own name stands.
 */
export function lookupPerson(rooms: Iterable<Pick<MyRoom, 'members'>>, people: readonly { personId: string; name: string }[], person: string): string | undefined {
  for (const room of rooms) {
    const member = room.members?.find((m) => m.key === person)
    if (member) return member.name
  }
  return people.find((p) => p.personId === person)?.name
}

/** A home row's last line from a host before names may start with the sender's id. */
export const withoutLeadingId = (line: string): string => line.replace(/^guest-[0-9a-f]{4,}(?=:| joined\b| left\b)/, UNNAMED_PERSON)

/**
 * A person list row for someone who may also be a contact: in that list a contact with no name is `contactName`'s words,
 * not the computer's "A guest".
 */
export const listedName = (name: string, contact: Parameters<typeof contactName>[0] | null): string => ownerName(name) ?? (contact ? contactName(contact) : name)

/**
 * `listedName` for the person the computer lists, with their contact found by account. Any contact counts, a live one
 * first: an ended one still says who they are, so the People card and every page it opens agree. A name only; what is
 * shared with them or listed stays on live contacts.
 */
export function listedPersonName(person: { name: string; userId?: string | null }, contacts: readonly (NonNullable<Parameters<typeof listedName>[1]> & { live: boolean; other: { userId: string } })[]): string {
  const theirs = person.userId ? contacts.filter((c) => c.other.userId === person.userId) : []
  return listedName(person.name, theirs.find((c) => c.live) ?? theirs[0] ?? null)
}

/** In a button, row or question about them, a person with no name is "this person": "Remove A guest" reads wrong. */
export const calledName = (name: string) => (name === UNNAMED_PERSON || name === NO_NAME ? 'this person' : name)
/** `calledName` where it starts a sentence. A real name is left as it is written. */
export const sentenceName = (name: string) => (name === 'this person' ? 'This person' : name)
