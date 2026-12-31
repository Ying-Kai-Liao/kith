// The "Your name" card's rules (Settings › Account, and the web app's account menu). Pure; the card is
// views/settings/NameCard.

/** The line under the card: who sees the name, or what they see without one. */
export const nameFooter = (name: string | null) =>
  name ? 'Everyone in your groups sees it next to your messages.' : 'People in your groups see “A guest” until you add it.'

/** The row being edited. `draft` is null until something is typed, so an untouched field follows the saved name. */
export interface NameEdit {
  /** The name the edit started from. */
  opened: string
  draft: string | null
}

export const editName = (name: string | null): NameEdit => ({ opened: name ?? '', draft: null })

export const fieldValue = (edit: NameEdit, saved: string | null) => edit.draft ?? saved ?? ''

/**
 * Save is on only for a new, non-empty name. Text equal to what the edit started from doesn't count, so a name changed
 * on another device meanwhile is never overwritten by a field left as it was.
 */
export function canSaveName(edit: NameEdit, saved: string | null): boolean {
  const said = edit.draft?.trim()
  return !!said && said !== edit.opened.trim() && said !== (saved ?? '').trim()
}
