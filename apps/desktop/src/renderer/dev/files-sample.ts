// Dev only: the designer's work-files data (its real file names), for the Work and project galleries. Never imported by
// the app. `fetch` puts one file in each state of a fetch.
import { normalizeBot, type Bot } from '@shared/models'
import type { Opening } from '../store/project-files'
import { faceOfBot } from '../views/project/agents'
import type { FileFacts, FilesHost } from '../views/project/FileBits'
import type { FileItem } from '../views/project/files'

const CREW: Record<string, string> = { coder: 'coder', designer: 'designer', architect: 'builder', devops: 'devops', personal: 'personal', image: 'image', video: 'video' }
export const BOTS = new Map<string, Bot>(Object.entries(CREW).map(([name, crew]) => [name, normalizeBot({ id: name, name, avatarSource: `crew:${crew}` })]))

export const now = Date.now()
export const MIN = 60_000
export const HOUR = 60 * MIN
export const DAY = 24 * HOUR

const at = (name: string, ago: number, agent: string | null, over: Partial<FileItem>): FileItem =>
  ({ id: name, name, kind: 'file', changedAt: now - ago, agent, computerId: 'mac', ...over })
const doc = (name: string, ago: number, agent: string | null, size: number) => at(name, ago, agent, { size })
const dir = (name: string, ago: number, agent: string | null, count: number) => at(name, ago, agent, { kind: 'folder', count })

/** Hours ago, kept on today's side of midnight, so "Today" holds the same four whatever the clock says. */
const today = (hours: number) => Math.min(hours * HOUR, (now - new Date(now).setHours(0, 0, 0, 0)) * (hours / 10))

export const KITH_FILES: FileItem[] = [
  dir('work-files', 12 * MIN, 'designer', 9),
  doc('kith-party-v2.mp4', today(3), 'video', 38_000_000),
  dir('daily-review', today(5), 'architect', 31),
  doc('ci-minutes-december.csv', today(8), 'devops', 84_000),
  doc('sky-header-night.webp', DAY, 'image', 412_000),
  doc('rel016-body.md', DAY + HOUR, 'coder', 6000),
  dir('group-catch-up', 4 * DAY, 'designer', 14),
  dir('party-storyboard-sky', 5 * DAY, 'video', 22),
  doc('2026-12-19-multi-agent-cowork-section-7-review.md', 7 * DAY, 'architect', 22_000),
  dir('forensics', 9 * DAY, 'devops', 6),
  dir('shots-agent-tools', 14 * DAY, 'coder', 40),
  dir('routines', 21 * DAY, 'designer', 18),
  doc('kith-party-v1.mp4', 22 * DAY, 'video', 36_000_000),
  doc('Kith brand notes.pdf', 35 * DAY, null, 2_100_000),
]
export const KITH_LONG: FileItem[] = [
  doc('2026-12-19-multi-agent-cowork-section-7-review.md', 4 * MIN, 'architect', 22_000),
  dir('prompt-trim-2026-12-27', HOUR, 'designer', 6),
  doc('kith-party-v2.mp4', 3 * HOUR, 'video', 38_000_000),
]
export const PG_FILES: FileItem[] = [
  doc('心安衛士_簡報版_83s_暫用旁白美佳.mp4', 2 * HOUR, 'video', 52_000_000),
  doc('Booth loop 60s.mp4', 3 * HOUR, 'video', 24_000_000),
  doc('volunteer-signup-v2.pdf', 5 * HOUR, 'designer', 1_200_000),
  dir('booth-flow', DAY, 'coder', 7),
  doc('donation-poster.png', 2 * DAY, 'image', 3_400_000),
  doc('品牌說明.md', 6 * DAY, null, 6000),
]

/** `openings` by file name. A file held by 'mini' is another computer's. */
export function filesHost(openings: Record<string, Opening['kind'] | 'refused'> = {}, away: string[] = []): FilesHost {
  return {
    facts: (_project, file): FileFacts => {
      const bot = file.agent ? BOTS.get(file.agent) : undefined
      const kind = openings[file.name]
      return {
        who: bot ? { name: bot.name, ...faceOfBot(bot) } : undefined,
        computer: 'Mac mini',
        here: !away.includes(file.name) && !kind,
        opening: kind === 'getting'
          ? { kind, here: false, at: now }
          : kind
            ? { kind: 'failed', here: false, at: Date.now(), refused: kind === 'refused', message: kind === 'refused' ? 'That file is too large to open here (over 100 MB).' : null }
            : undefined,
      }
    },
    open: () => {},
  }
}
