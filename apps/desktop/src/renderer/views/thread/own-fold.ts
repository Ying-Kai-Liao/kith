/** A message of Kai's longer than this many lines folds to a gist. */
export const OWN_LINES = 4
const SENTENCE_MIN = 12
const GIST_MAX = 140

/**
 * The gist of a long message: its first sentence when that is at least 12 characters (and fits), else the first 140
 * characters with an ellipsis.
 */
export function gistOf(text: string): string {
  const flat = text.trim().replace(/\s+/g, ' ')
  const end = flat.search(/[.!?](\s|$)/)
  if (end + 1 >= SENTENCE_MIN && end + 1 <= GIST_MAX) return flat.slice(0, end + 1)
  return flat.length > GIST_MAX ? `${flat.slice(0, GIST_MAX).trimEnd()}…` : flat
}

/** What a long message of Kai's shows closed: the gist and how many lines "more" opens; null for four lines or fewer. */
export function ownFold(text: string | undefined): { gist: string; lines: number } | null {
  if (!text) return null
  const lines = text.trimEnd().split('\n').length
  return lines > OWN_LINES ? { gist: gistOf(text), lines } : null
}
