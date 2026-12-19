/**
 * What the app says a working agent is doing. The host's `activity` is the raw tool-call title ("Read /path",
 * "Edit `file`", or the shell command itself), which is plumbing: apps never show it (the 11-30 rule). Only the
 * generic phrases the host itself sets pass through; a tool title becomes a plain phrase by its leading verb, and
 * anything unrecognised, a shell command included, is "Working…".
 */
const THINKING = new Set(['Thinking…', 'Typing…'])

export function activityPhrase(activity: string | null | undefined): string {
  const text = (activity ?? '').trim()
  if (!text) return 'Working…'
  if (THINKING.has(text)) return text
  // Only the first word counts, and only when a space (or nothing) follows it: "Read /x" is a title, "Readme.sh" is not.
  const verb = /^([A-Za-z]+)(?:\s|$)/.exec(text)?.[1]
  switch (verb) {
    case 'Read':
    case 'Grep':
    case 'Glob':
      return 'Reading files…'
    case 'Edit':
    case 'Write':
    case 'MultiEdit':
      return 'Editing files…'
    case 'WebFetch':
    case 'WebSearch':
      return 'Looking online…'
    default:
      return 'Working…'
  }
}
