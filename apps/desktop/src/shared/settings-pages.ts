/** The Settings window's pages, in the sidebar's order (the same list as the iPhone's, then the Mac-only pages). */
export const SETTINGS_PAGES = ['account', 'shared', 'crew', 'computers', 'people', 'keys', 'accounts', 'bots', 'voice', 'usage', 'notifications', 'privacy', 'updates', 'about'] as const
export type SettingsPage = (typeof SETTINGS_PAGES)[number]

export const isSettingsPage = (v: unknown): v is SettingsPage => typeof v === 'string' && (SETTINGS_PAGES as readonly string[]).includes(v)

/** `shared` (Shared with you) shows only to a person connected to someone else's computer and is not in the profile menu. `computers` and `people` are kept as page names for the menu, the chat window and the recovery sheet; their content now lives in Account (People is a section there). */
export const resolveSettingsPage = (page: SettingsPage): SettingsPage => (page === 'computers' || page === 'people' ? 'account' : page)
