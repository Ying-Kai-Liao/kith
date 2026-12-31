/**
 * Whether a key is the input method's (a Chinese one composing, or confirming): it then never picks, moves, closes or
 * sends. Safari ends the composition before the confirming Return's keydown, which only its keyCode 229 still tells.
 */
export const imeKey = (composing: boolean, event: { isComposing: boolean; keyCode: number }): boolean => composing || event.isComposing || event.keyCode === 229

export function composerEnter(event: {
  key: string; shiftKey: boolean; altKey: boolean; repeat: boolean
  isComposing: boolean; keyCode: number
}): 'send' | 'newline' | 'ignore' {
  if (event.key !== 'Enter' || imeKey(false, event)) return 'ignore'
  if (event.shiftKey || event.altKey) return 'newline'
  return event.repeat ? 'ignore' : 'send'
}
