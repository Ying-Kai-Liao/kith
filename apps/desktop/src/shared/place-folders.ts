// Pure logic for choosing the folder a place (a bot's chat, a thread, a task) works in.
// The wire contract is serve/docs/place-folders.md.

/** Where a place works. `folder` is absent from a host that predates place folders. */
export interface PlaceFolder {
  kind: 'project' | 'folder' | 'workspace'
  project?: string
  path: string | null
  name: string
  inherited: boolean
  missing?: boolean
}

/** One entry of Kith's project registry (`projects`). */
export interface ProjectInfo {
  id: string
  path: string | null
  paths: string[]
  parent: string | null
  exists: boolean
}

export interface RecentFolder {
  path: string
  name: string
  project: string | null
}

/** What a picker hands back: exactly one of these goes to `setPlaceFolder` / `send`. */
export type StartingFolder = { project: string } | { folder: string }
export type PlaceSelection = StartingFolder | { clear: true }

/** Lenient read of a host's `folder`: anything unusable is absent, which hides the header chip. */
export function normalizeFolder(raw: unknown): PlaceFolder | null {
  if (!raw || typeof raw !== 'object') return null
  const f = raw as Partial<PlaceFolder>
  if (f.kind !== 'project' && f.kind !== 'folder' && f.kind !== 'workspace') return null
  return {
    kind: f.kind,
    ...(f.project ? { project: f.project } : {}),
    path: f.path ?? null,
    name: f.name ?? (f.kind === 'workspace' ? 'Workspace' : (f.path ?? '').split('/').filter(Boolean).pop() ?? ''),
    inherited: f.inherited ?? false,
    ...(f.missing ? { missing: true } : {}),
  }
}

/** `My Project_v2` -> `my-project-v2`: lowercase words joined by single dashes, as `kith project add` wants. */
export function projectIdFromName(name: string) {
  return name
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
}

export const isProjectId = (id: string) => /^[a-z0-9]+(-[a-z0-9]+)*$/.test(id)

export const lastComponent = (path: string) => path.split('/').filter(Boolean).pop() ?? path

/** The registered project whose folder is `path`, if any (the listing's own `project` wins). */
export function projectAt(path: string, projects: ProjectInfo[], listed: string | null = null): string | null {
  if (listed) return listed
  const clean = path.replace(/\/+$/, '')
  return projects.find((p) => (p.path ?? '').replace(/\/+$/, '') === clean || p.paths.some((q) => q.replace(/\/+$/, '') === clean))?.id ?? null
}

export interface PickerSections {
  projects: { id: string; path: string | null; disabled: boolean; current: boolean }[]
  recent: { path: string; name: string; project: string | null; current: boolean }[]
}

/** The picker's lists in order: hq projects (missing ones dimmed), then recent folders. */
export function pickerSections(projects: ProjectInfo[], recent: RecentFolder[], current: PlaceFolder | null): PickerSections {
  return {
    projects: projects.map((p) => ({
      id: p.id,
      path: p.path,
      disabled: !p.exists,
      current: !current?.inherited && current?.kind === 'project' && current.project === p.id,
    })),
    recent: recent.map((r) => ({
      ...r,
      current: !current?.inherited && !!current && current.path === r.path,
    })),
  }
}

/** The selection for a recent folder: its project when it is one. */
export const selectionOfRecent = (r: { path: string; project: string | null }): PlaceSelection => (r.project ? { project: r.project } : { folder: r.path })

/**
 * `text` cut to `max` characters with the middle replaced by an ellipsis, so a long folder name keeps its
 * start and its end (the last folder name is the part that tells places apart).
 */
export function middleEllipsis(text: string, max: number) {
  const chars = Array.from(text)
  if (chars.length <= max || max < 3) return text
  const keep = max - 1
  const head = Math.ceil(keep / 2)
  const tail = keep - head
  return chars.slice(0, head).join('') + '…' + chars.slice(chars.length - tail).join('')
}

/** The header chip's longest label; the full name stays in the tooltip. */
const CHIP_LABEL_MAX = 26

/** A short line for the header chip, and its icon. */
export function chipOf(folder: PlaceFolder) {
  return {
    label: middleEllipsis(folder.name, CHIP_LABEL_MAX),
    icon: folder.kind === 'project' ? 'arrow.triangle.branch' : folder.kind === 'folder' ? 'folder' : 'house.fill',
    title: folder.path ?? folder.name,
  }
}

/** Changing the folder starts a fresh session; only worth a confirm when there is a conversation to lose. */
export const needsConfirm = (messages: number) => messages > 0

/**
 * Where a new task of this bot starts when nothing is picked: its default project, else its own folder or
 * workspace. Not the chat's current folder, which a pick on the chat may have changed.
 */
export function defaultFolderOf(bot: { folder: PlaceFolder | null; project: string | null; cwd: string; managedWorkspace: boolean }): PlaceFolder | null {
  // A host without place folders sends none; then there is nothing to show.
  if (!bot.folder) return null
  if (bot.project) return { kind: 'project', project: bot.project, path: null, name: bot.project, inherited: true }
  if (bot.managedWorkspace || !bot.cwd) return { kind: 'workspace', path: null, name: 'Workspace', inherited: true }
  return { kind: 'folder', path: bot.cwd, name: lastComponent(bot.cwd), inherited: true }
}

// MARK: the room project (a group's own pick; every owner agent in the room works in it)

/** What a room says when it has no project: each agent works where it would alone. */
export const ROOM_NO_PROJECT = `Each agent's folder`

/**
 * The room chip: muted with a folder while each agent keeps its own folder, the project with a branch once one is
 * picked, a warning while the project has no folder on this computer.
 */
export function roomChipOf(folder: PlaceFolder) {
  const picked = !folder.inherited
  const label = picked ? middleEllipsis(folder.project ?? folder.name, CHIP_LABEL_MAX) : ROOM_NO_PROJECT
  return {
    label,
    icon: folder.missing ? 'exclamationmark.triangle' : picked ? 'arrow.triangle.branch' : 'folder',
    tone: folder.missing ? 'attention' : picked ? 'secondary' : 'tertiary',
    aria: picked ? `Room project: ${folder.project ?? folder.name}. Change` : `Room project: each agent's folder. Choose a project`,
  } as const
}

/**
 * The room's folder from the group's own `project` (the host sends nothing else): none picked is each agent's folder;
 * a project not in `projects`, or with no folder on this computer, is missing. `projects` null (not loaded yet) shows
 * the pick plain.
 */
export function roomFolderOf(project: string | null, projects: ProjectInfo[] | null): PlaceFolder {
  if (!project) return { kind: 'workspace', path: null, name: ROOM_NO_PROJECT, inherited: true }
  const p = projects?.find((x) => x.id === project)
  const missing = projects !== null && (!p || !p.path || !p.exists)
  return { kind: 'project', project, path: p?.path ?? null, name: project, inherited: false, ...(missing ? { missing: true } : {}) }
}

/** "Ada, Remy and Sol", then "and N more" past three. */
export function joinNames(names: string[]) {
  if (names.length > 3) return `${names.slice(0, 3).join(', ')} and ${names.length - 3} more`
  if (names.length <= 1) return names[0] ?? ''
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** The confirm before a room with messages switches project (`project` null: back to each agent's folder). */
export function roomConfirm(project: string | null, agents: string[]) {
  return {
    title: `Switch the room to ${project ?? `each agent's folder`}?`,
    message: `${agents.length ? joinNames(agents) : 'The agents here'} start fresh sessions there. The messages stay; anything running stops.`,
  }
}

/** The room sheet's projects: those used lately first (in the order of the recent folders), then the rest as listed. */
export function roomProjectsOrder(projects: ProjectInfo[], recent: RecentFolder[]): ProjectInfo[] {
  const rank = new Map<string, number>()
  for (const r of recent) if (r.project && !rank.has(r.project)) rank.set(r.project, rank.size)
  return projects
    .map((p, i) => ({ p, key: rank.get(p.id) ?? rank.size + i }))
    .sort((a, b) => a.key - b.key)
    .map(({ p }) => p)
}

/** The footer under a group room's project picker. People get a sentence only when someone is seated, since most rooms have none. */
export function roomProjectNote(hasPeople: boolean): string {
  return hasPeople
    ? 'Every agent here works in it. People in the group can use it too, here and in 1:1 chats with your agents, while in the group.'
    : 'Every agent here works in it, and any you add later.'
}

/** The People footer in Room info; a project the group works in is named, since people can use it once they join. */
export function roomJoiningNote(project: string | null): string {
  return project
    ? `People see only what's said after joining, and can use ${project} with your agents. Every card comes to you.`
    : "People see only what's said after joining. Every card comes to you."
}
