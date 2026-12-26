// The two lines under Feed and Work in the sidebar: pure, so a node test covers them without a screen.

/** "coder posted", "coder and 3 more posted"; `names` are the agents with a post in the last day, newest first. */
export function feedLine(names: string[], asks = 0): string {
  if (asks > 0) return 'Needs your review'
  const unique = [...new Set(names)]
  if (!unique.length) return 'Nothing new'
  return unique.length === 1 ? `${unique[0]} posted` : `${unique[0]} and ${unique.length - 1} more posted`
}

/** "2 working", or that nothing runs. */
export const workLine = (working: number): string => (working > 0 ? `${working} working` : 'Nothing running')

/** A post counts for the Feed row's line for this long. */
export const RECENT_POST_MS = 86_400_000
