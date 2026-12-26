// The group routine a room message came from (host contract `Entry`: an agent's answer that a group routine's run posted
// has data.routine {id, name, run}). Pure: the chat row draws the name under the message from it.

/** The routine a run answered for: its id and name when it ran, and the run's id. */
export interface EntryRoutine {
  id: string
  name: string
  run: string
}

/** The routine an agent's message came from; null for any other message, from an older host and for a stamp missing its id or name. */
export function routineOf(entry: { kind: string; data: { routine?: unknown } }): EntryRoutine | null {
  if (entry.kind !== 'agent') return null
  const r = entry.data.routine
  if (!r || typeof r !== 'object') return null
  const { id, name, run } = r as Record<string, unknown>
  if (typeof id !== 'string' || !id || typeof name !== 'string' || !name.trim()) return null
  return { id, name: name.trim(), run: typeof run === 'string' ? run : '' }
}
