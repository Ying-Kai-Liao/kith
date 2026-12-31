// The signed-in person's own name in their Clerk account: whether they have one, and what "What's your name?" saves.
// Pure; used by the main process (Mac) and the browser's account.

/** Clerk's own name fields, as either API spells them. */
export interface ClerkNameFields {
  first?: string | null
  last?: string | null
  username?: string | null
}

const usable = (part: string | null | undefined) => {
  const said = part?.trim()
  return said && !said.includes('@') ? said : ''
}

/** The name the cloud reads for an account (first and last, else the username); null when it has none. */
export function accountName({ first, last, username }: ClerkNameFields): string | null {
  return [usable(first), usable(last)].filter(Boolean).join(' ') || usable(username) || null
}

export const NAME_MAX = 100

/** When saving the name failed with nothing better to say. */
export const NAME_SAVE_FAILED = "Couldn't save your name. Check your connection and try again."

/** Null when the typed name may be saved, else the sentence to show. */
export function nameProblem(name: unknown): string | null {
  const said = typeof name === 'string' ? name.trim() : ''
  if (!said) return 'Type your name.'
  if (said.includes('@')) return "A name can't contain “@”."
  // Control and text-direction characters would be dropped later; refuse them here.
  if (/[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/.test(said)) return "That name has characters that can't be used."
  if ([...said].length > NAME_MAX) return `A name is at most ${NAME_MAX} characters.`
  return null
}

/** One field into Clerk's two: split at the first space; a name with no space (such as a Chinese one) is all first name. */
export function splitName(name: string): { first: string; last: string } {
  const said = name.trim()
  const at = said.search(/\s/)
  return at < 0 ? { first: said, last: '' } : { first: said.slice(0, at), last: said.slice(at).trim() }
}
