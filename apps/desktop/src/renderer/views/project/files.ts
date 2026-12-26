// A project's files as Work and the project page show them: pure, so a node test covers it without a screen. What a
// click may open is not decided here: that is the main process's (shared/open-rule.ts).
import type { ProjectFile, Received } from '../../../shared/host-contract.gen.ts'

export type HostFile = Received<ProjectFile>
/** A file and the computer that holds it. */
export type FileItem = HostFile & { computerId: string }

export interface ComputerFiles {
  computerId: string
  files: HostFile[]
  total: number
}

export const fileKey = (computerId: string, project: string, id: string) => `${computerId}\u0000${project}\u0000${id}`

/** One project's files over every computer, newest first then by name; the totals add up. */
export function mergeFiles(sources: ComputerFiles[]): { files: FileItem[]; total: number } {
  const files = sources.flatMap((s) => s.files.map((f) => ({ ...f, computerId: s.computerId })))
  files.sort((a, b) => b.changedAt - a.changedAt || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
  return { files, total: sources.reduce((n, s) => n + s.total, 0) }
}

/** Names on Work's line, and rows of a project page's Files section. */
export const LINE_FILES = 3
export const PAGE_FILES = 6
/** Rows of All files before "Load more files", and how many each press adds. */
export const ALL_PAGE = 30

export type Glyph = 'doc' | 'pic' | 'video' | 'audio' | 'page' | 'folder' | 'data'

/** A name's extension, at most five letters or digits: anything longer is part of the name. */
const EXT = /^(.+?)(\.[A-Za-z0-9]{1,5})$/

/** The two parts of a name: the stem may be shortened, the extension never. A folder has no extension. */
export function splitName(name: string, folder: boolean): { stem: string; ext: string } {
  const m = folder ? null : EXT.exec(name)
  return m ? { stem: m[1], ext: m[2] } : { stem: name, ext: '' }
}

const KINDS: [RegExp, Glyph, string][] = [
  [/^(mp4|mov|webm|m4v)$/, 'video', 'Video'],
  [/^(png|jpe?g|webp|gif|heic|svg)$/, 'pic', 'Picture'],
  [/^pdf$/, 'doc', 'PDF'],
  [/^(md|txt|docx?|rtf|pages)$/, 'doc', 'Document'],
  [/^html?$/, 'page', 'Page'],
  [/^(json|csv|tsv|xlsx?|numbers|yaml|yml)$/, 'data', 'Data'],
  [/^(mp3|wav|m4a|aiff?)$/, 'audio', 'Audio'],
  [/^log$/, 'doc', 'Text'],
]

export function kindOf(file: Pick<HostFile, 'kind' | 'name'>): { glyph: Glyph; word: string } {
  if (file.kind === 'folder') return { glyph: 'folder', word: 'Folder' }
  const ext = splitName(file.name, false).ext.slice(1).toLowerCase()
  const hit = KINDS.find(([re]) => re.test(ext))
  return hit ? { glyph: hit[1], word: hit[2] } : { glyph: 'doc', word: 'File' }
}

/** "412 KB", "1.2 MB": decimal units as Finder counts them, one decimal under 10. */
export function sizeWord(bytes: number): string {
  let value = bytes / 1000
  let unit = 'KB'
  for (const next of ['MB', 'GB']) {
    // 999.6 KB would read "1000 KB".
    if (Math.round(value) < 1000) break
    value /= 1000
    unit = next
  }
  const shown = value < 10 ? Math.round(value * 10) / 10 : Math.round(value)
  return `${bytes > 0 ? Math.max(shown, 0.1) : 0} ${unit}`
}

export const filesWord = (n: number, more = false) => `${n.toLocaleString('en-US')}${more ? '+' : ''} ${n === 1 && !more ? 'file' : 'files'}`

/** A row's kind with its size, or with the files inside a folder ("2,000+ files" when the host stopped counting). */
export function metaWord(file: HostFile): string {
  const { word } = kindOf(file)
  const more = file.kind === 'folder' ? (file.count == null ? '' : filesWord(file.count, !!file.countMore)) : file.size == null ? '' : sizeWord(file.size)
  return more ? `${word} · ${more}` : word
}

const segmenter = new Intl.Segmenter()
/** What a reader counts as one character, so an emoji or a combined letter is never cut in two. */
export const graphemes = (text: string) => Array.from(segmenter.segment(text), (s) => s.segment)

/** `keep` characters of a stem with "…" in the middle: about 55% from the start, the rest from the end. */
export function shorten(chars: string[], keep: number): string {
  if (keep >= chars.length) return chars.join('')
  const head = Math.ceil(keep * 0.55)
  const tail = keep - head
  return `${chars.slice(0, head).join('')}…${tail ? chars.slice(-tail).join('') : ''}`
}

/** The longest form of `stem` that fits; `fits` measures one. At least one character stays. */
export function fitStem(stem: string, fits: (shown: string) => boolean): string {
  if (fits(stem)) return stem
  const chars = graphemes(stem)
  let low = 1
  let high = Math.max(1, chars.length - 1)
  while (low < high) {
    const mid = Math.ceil((low + high) / 2)
    if (fits(shorten(chars, mid))) low = mid
    else high = mid - 1
  }
  return shorten(chars, low)
}

export interface FileGroup {
  title: string
  files: FileItem[]
}

/**
 * All files by the day they changed: today, the seven days before it, earlier. Calendar days, so a change of clock
 * moves no file. A search keeps the names that contain it, still by day.
 */
export function groupFiles(files: FileItem[], now = Date.now(), query = ''): FileGroup[] {
  const q = query.trim().toLowerCase()
  const today = new Date(now)
  today.setHours(0, 0, 0, 0)
  const week = new Date(today)
  week.setDate(week.getDate() - 7)
  const hit = q ? files.filter((f) => f.name.toLowerCase().includes(q)) : files
  return [
    { title: 'Today', files: hit.filter((f) => f.changedAt >= today.getTime()) },
    { title: 'This week', files: hit.filter((f) => f.changedAt < today.getTime() && f.changedAt >= week.getTime()) },
    { title: 'Earlier', files: hit.filter((f) => f.changedAt < week.getTime()) },
  ].filter((g) => g.files.length)
}

/** The first `shown` files over all the groups. */
export function limitFiles(groups: FileGroup[], shown: number): FileGroup[] {
  let left = shown
  return groups.flatMap((g) => {
    const files = g.files.slice(0, Math.max(0, left))
    left -= files.length
    return files.length ? [{ ...g, files }] : []
  })
}

/** Files that arrive this long after Work's topics, with none kept, wait for the next read so the page doesn't jump. */
export const LINE_LATE_MS = 2000

/** Whether Work draws a project's line: its files came with the topics (or before), or a later read has come back since. */
export function lineShows(kept: { firstAt: number; firstRead: number }, reads: number, topicsAt: number): boolean {
  return kept.firstAt <= topicsAt + LINE_LATE_MS || reads > kept.firstRead
}
