// The drawn face of a person with no photo, the same on every app: a sky picked from their key, and their first letter.
// Pure. `hashSeed` (logic.ts) hashes UTF-16 units, so it differs from the other app on a key with non-ASCII in it.
import { SKY_PRESETS, type SkyLook } from './logic.ts'

/** The seed of the owner, who has no key. */
export const OWNER_SEED = 'owner'

/** FNV-1a, 32 bit, over the UTF-8 bytes. */
export function fnv1aUtf8(text: string): number {
  let h = 0x811c9dc5
  for (const byte of new TextEncoder().encode(text)) {
    h ^= byte
    h = Math.imul(h, 0x01000193)
  }
  return h >>> 0
}

/** `sent` is the host's number for this person's account (0 to 7); absent or anything else, the seed picks. */
export const skyOf = (seed: string, sent?: number | null): SkyLook =>
  (typeof sent === 'number' ? SKY_PRESETS[sent] : undefined) ?? SKY_PRESETS[fnv1aUtf8(seed) % SKY_PRESETS.length]!

/** White on the three dark skies, ink on the others. */
export const letterInk = (look: SkyLook) => (look.name === 'night' || look.name === 'dusk' || look.name === 'twilight' ? '#ffffff' : '#14161b')

/** The first character of a name; null for none, so a placeholder ("A guest", "No name yet") is never an initial. */
export function faceLetter(name: string | null | undefined): string | null {
  const said = name?.trim()
  if (!said || said === 'A guest' || said === 'The owner' || said === 'No name yet' || said === 'Deleted account') return null
  return [...said][0]!.toUpperCase()
}
