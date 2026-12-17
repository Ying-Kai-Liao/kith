// What a Feed card draws, read out of a post: pure, so a node test covers it without a screen.
import type { Entry, SharedFile } from '../../../shared/models.ts'
import type { FeedPost } from '../../store/feed-posts.ts'

/** The one attachment of a post. `none` is a post without one, or one of a type this app doesn't know: the plain card. */
export type FeedAttachment =
  | { type: 'file'; file: SharedFile }
  | { type: 'video'; file: SharedFile }
  | { type: 'page'; file: SharedFile | null; shot: SharedFile | null }
  | { type: 'number'; value: number; unit: string | null; delta: number | null; tone: 'good' | 'bad' | null }
  | { type: 'link'; url: string }
  | { type: 'blocks'; blocks: unknown[]; twin: string }
  | { type: 'none' }

const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null)

function fileOf(v: unknown): SharedFile | null {
  const f = obj(v)
  if (!f || typeof f.id !== 'string' || typeof f.name !== 'string' || typeof f.size !== 'number') return null
  return f as unknown as SharedFile
}

export function attachmentOf(post: Pick<FeedPost, 'attachment'>): FeedAttachment {
  const a = obj(post.attachment)
  if (!a) return { type: 'none' }
  switch (a.type) {
    case 'file':
    case 'video': {
      const file = fileOf(a.file)
      return file ? { type: a.type, file } : { type: 'none' }
    }
    case 'page':
      return { type: 'page', file: fileOf(a.file), shot: fileOf(a.shot) }
    case 'number':
      return typeof a.value === 'number' ? { type: 'number', value: a.value, unit: typeof a.unit === 'string' ? a.unit : null, delta: typeof a.delta === 'number' ? a.delta : null, tone: a.tone === 'good' || a.tone === 'bad' ? a.tone : null } : { type: 'none' }
    case 'link':
      return typeof a.url === 'string' ? { type: 'link', url: a.url } : { type: 'none' }
    case 'blocks':
      return Array.isArray(a.blocks) ? { type: 'blocks', blocks: a.blocks, twin: typeof a.twin === 'string' ? a.twin : '' } : { type: 'none' }
    default:
      return { type: 'none' }
  }
}

/** A merges post's PRs: `{id, title}` each; an item that doesn't have both is left out. */
export function mergeItems(post: Pick<FeedPost, 'items'>): { id: string; title: string }[] {
  return post.items.flatMap((i) => {
    const o = obj(i)
    return o && o.id != null && typeof o.title === 'string' ? [{ id: String(o.id), title: o.title }] : []
  })
}

/** A routine's last runs as the host sends them; true when the run went well. */
export function runItems(post: Pick<FeedPost, 'items'>): boolean[] {
  return post.items.flatMap((i) => {
    const o = obj(i)
    return o && typeof o.ok === 'boolean' ? [o.ok] : []
  })
}

/** How many merged PRs show before "+N more". */
export const MERGES_SHOWN = 3

/** Only an https link opens: the host's rule for links in a post. */
export const openableUrl = (url: string): string | null => {
  try {
    const u = new URL(url)
    return u.protocol === 'https:' ? u.href : null
  } catch {
    return null
  }
}

/** "2m", "1h", "3d": how long ago a post changed. */
export function ago(at: number, now = Date.now()): string {
  const d = Math.max(0, now - at)
  if (d < 60_000) return 'now'
  if (d < 3_600_000) return `${Math.floor(d / 60_000)}m`
  if (d < 86_400_000) return `${Math.floor(d / 3_600_000)}h`
  return `${Math.floor(d / 86_400_000)}d`
}

/** A number the card shows: whole numbers as they are, others to at most two places. */
export const numberText = (n: number) => (Number.isInteger(n) ? n.toLocaleString() : n.toLocaleString(undefined, { maximumFractionDigits: 2 }))

/** The link's host, for the row ("github.com"). */
export const linkCaption = (url: string): string => {
  try {
    return new URL(url).host
  } catch {
    return url
  }
}

/** An agent's question to the person with answers of its own, as the host says (`toolName`); a host that doesn't send the name, or a question without two options, stays a permission card (iOS's `isQuestion`). */
export const isQuestion = (e: Entry) => e.kind === 'permission' && e.data.toolName === 'AskUserQuestion' && (e.data.options?.length ?? 0) >= 2

/** A page's name on its card: the file name without its extension. */
export const pageName = (file: SharedFile | null, fallback: string) => file?.name.replace(/\.(html?|md)$/i, '') || fallback
