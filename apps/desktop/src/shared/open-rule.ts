// What a click on a project's file may do, and what a fetched copy may be called. The main process decides with these
// (main/project-files.ts). Agents and other computers choose these names, so the rule is an allow list: anything not
// on it is only shown in Finder.

/** Extensions whose app only shows or plays the file. Nothing that runs, installs, links elsewhere or takes macros. */
const OPENS = new Set([
  'txt', 'md', 'pdf', 'rtf', 'log', 'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'pages', 'numbers', 'key', 'odt', 'ods', 'odp',
  'csv', 'tsv', 'json', 'yaml', 'yml',
  'png', 'jpg', 'jpeg', 'gif', 'webp', 'heic', 'heif', 'tif', 'tiff', 'bmp', 'svg',
  'mp4', 'mov', 'm4v', 'webm', 'mp3', 'wav', 'm4a', 'aac', 'aif', 'aiff', 'flac', 'ogg',
  'html', 'htm',
])

export interface Found {
  name: string
  folder: boolean
  /** Any execute bit of a file. */
  executable: boolean
  /** A file that is a Finder alias: opening it opens whatever it points to. */
  alias: boolean
  /** A folder laid out like an app or a plug-in (`Contents`, `Info.plist`). */
  bundled: boolean
}

/** 'open': the file in its app, or the folder in Finder. 'reveal': only shown in Finder. */
export function openRule(found: Found): 'open' | 'reveal' {
  const dot = found.name.lastIndexOf('.')
  const ext = dot > 0 ? found.name.slice(dot + 1).toLowerCase() : ''
  // macOS launches a folder by its extension ("x.app"); a version number ("release-0.1.5") is no extension.
  if (found.folder) return found.bundled || (ext && !/^\d+$/.test(ext)) ? 'reveal' : 'open'
  return !found.executable && !found.alias && OPENS.has(ext) ? 'open' : 'reveal'
}

const NAME_BYTES = 200
const bytes = (text: string) => new TextEncoder().encode(text).length

/** Another computer's file name as one name inside our own folder: never a path, never `.` or `..`, never hidden. */
export function fetchedName(name: string): string {
  const clean = name.replace(/[/\\:\x00-\x1f\x7f]/g, '_').replace(/^\.+/, '')
  if (!clean) return 'file'
  if (bytes(clean) <= NAME_BYTES) return clean
  // The extension says what may open it, so the cut comes before it.
  const dot = clean.lastIndexOf('.')
  const ext = dot > 0 && bytes(clean.slice(dot)) <= 20 ? clean.slice(dot) : ''
  const stem = Array.from(clean.slice(0, clean.length - ext.length))
  while (stem.length && bytes(stem.join('') + ext) > NAME_BYTES) stem.pop()
  return stem.join('') + ext || 'file'
}

/** A listed file that isn't there any more, in the host's words. Trying again can't help. */
export const GONE_WORDS = 'That file is no longer on the host computer.'
