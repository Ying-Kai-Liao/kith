// Who is in a group, in words: the line a group shows before anything was said, and under its name on the info page.
// Pure, so every place that counts says it the same way.

const counted = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`

/**
 * "3 people, 1 agent", "3 people", "2 agents", "Only you". `people` includes the viewer, so one person is nobody else and
 * is left out, as any zero is.
 */
export function groupCount(people: number, agents: number): string {
  const parts = [
    people > 1 ? counted(people, 'person', 'people') : null,
    agents > 0 ? counted(agents, 'agent', 'agents') : null,
  ].filter(Boolean)
  return parts.length ? parts.join(', ') : 'Only you'
}
