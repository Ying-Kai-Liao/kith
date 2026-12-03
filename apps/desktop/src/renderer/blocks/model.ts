// What the block renderers decide without drawing: limits read from the contract, text folding, the tiny markdown,
// chart numbers, which hrefs may open, and an ask's answered or expired state. Pure, so node --test covers it.
import { LIMITS, PLACES, type Answer, type ChoiceOption, type Field, type Place, type Received, type Target } from '../../shared/blocks-contract.gen.ts'

/** The place's own rule for how many rows show before "See all": the contract's, never a copy. */
export const shownRows = (place: Place): number | undefined => (PLACES[place] as { shown?: { rows?: number } }).shown?.rows

/** Whether the place holds this block type; a type the place doesn't hold draws its fallback instead. */
export const placeHolds = (place: Place, type: string): boolean => (PLACES[place].types as readonly string[]).includes(type)

export const foldAt = LIMITS['TextBlock.md'].foldAt

/** Past `at` characters a text folds to the lines that fit, plus "more · N lines". Nothing is cut inside a line unless the first line alone is too long. */
export function foldText(md: string, at: number = foldAt): { shown: string; hidden: number } {
  if (md.length <= at) return { shown: md, hidden: 0 }
  const lines = md.split('\n')
  const kept: string[] = []
  let used = 0
  for (const line of lines) {
    if (kept.length > 0 && used + line.length > at) break
    kept.push(line)
    used += line.length + 1
  }
  let shown = kept.join('\n')
  if (shown.length > at) shown = `${shown.slice(0, at).trimEnd()}…`
  return { shown, hidden: Math.max(1, lines.length - kept.length) }
}

export type Inline = { kind: 'text' | 'bold' | 'italic' | 'code'; text: string }
export type MdBlock = { kind: 'p'; inline: Inline[] } | { kind: 'ul'; items: Inline[][] }

/** **bold**, *italic* and `code`, nothing else: a link or HTML in `md` stays the characters it is. */
export function parseInline(s: string): Inline[] {
  const out: Inline[] = []
  const re = /\*\*(.+?)\*\*|\*(.+?)\*|`(.+?)`/g
  let at = 0
  for (let m = re.exec(s); m; m = re.exec(s)) {
    if (m.index > at) out.push({ kind: 'text', text: s.slice(at, m.index) })
    if (m[1] !== undefined) out.push({ kind: 'bold', text: m[1] })
    else if (m[2] !== undefined) out.push({ kind: 'italic', text: m[2] })
    else out.push({ kind: 'code', text: m[3]! })
    at = m.index + m[0].length
  }
  if (at < s.length) out.push({ kind: 'text', text: s.slice(at) })
  return out
}

/** Paragraphs (a blank line splits them; single newlines stay breaks) and `-` bullets. */
export function parseMd(md: string): MdBlock[] {
  const out: MdBlock[] = []
  let para: string[] = []
  let list: Inline[][] | null = null
  const flush = () => {
    if (para.length) out.push({ kind: 'p', inline: parseInline(para.join('\n')) })
    para = []
  }
  for (const line of md.split('\n')) {
    const bullet = /^\s*[-•]\s+(.*)$/.exec(line)
    if (bullet) {
      flush()
      if (!list) {
        list = []
        out.push({ kind: 'ul', items: list })
      }
      list.push(parseInline(bullet[1]!))
      continue
    }
    list = null
    if (line.trim() === '') flush()
    else para.push(line)
  }
  flush()
  return out
}

/** The chart's y as the contract says: digits of |y| padded to decimals+1, a '.', '-' in front when negative, then prefix and suffix. */
export function fmtY(y: number, decimals: number | null | undefined, prefix?: string | null, suffix?: string | null): string {
  const d = Math.max(0, Math.min(2, decimals ?? 0))
  let digits = String(Math.abs(Math.trunc(y))).padStart(d + 1, '0')
  if (d > 0) digits = `${digits.slice(0, -d)}.${digits.slice(-d)}`
  return `${prefix ?? ''}${y < 0 ? '-' : ''}${digits}${suffix ?? ''}`
}

/** An https address, or nothing: no http, javascript:, data: or file:. */
export function safeHref(href: string | null | undefined): string | undefined {
  if (!href) return undefined
  try {
    const u = new URL(href)
    return u.protocol === 'https:' && u.hostname ? u.href : undefined
  } catch {
    return undefined
  }
}

export const domainOf = (href: string | null | undefined): string => {
  const h = safeHref(href)
  return h ? new URL(h).hostname.replace(/^www\./, '') : ''
}

/** Whether a target can be opened: a url only with an https href; any other kind needs a ref; a kind this app doesn't know never. */
export function openable(t: Received<Target> | null | undefined): t is Target {
  if (!t) return false
  if (t.to === 'url') return safeHref(t.href) !== undefined
  if ((t.to as string) === 'unknown') return false
  return typeof t.ref === 'string' && t.ref !== ''
}

/** "14 of 16 merged": what a progress bar reads as. */
export const progressText = (done: number, total: number, unit?: string | null): string => `${done} of ${total}${unit ? ` ${unit}` : ''}`
export const progressFraction = (done: number, total: number): number => (total > 0 ? Math.max(0, Math.min(1, done / total)) : 0)

/** m:ss, or h:mm:ss from an hour. */
export function fmtDuration(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const ss = String(s % 60).padStart(2, '0')
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}

/** An ask whose `until` has passed (`now` is the host's clock in ms, passed in so a render is the same twice). */
export const isExpired = (until: number | null | undefined, now: number | undefined): boolean => until != null && now != null && now >= until

/** The words a choice's pill folds to: the picked labels, or ids the options no longer carry. */
export function pickedLabels(options: ChoiceOption[], answer: Answer): string[] {
  return (answer.picked ?? []).map((id) => options.find((o) => o.id === id)?.label ?? id)
}

type RField = Received<Field>

/** The words a form's pill folds to: each answered value joined, with a pickOne's option label. */
export function answeredValues(fields: RField[], answer: Answer): string {
  const values = answer.values ?? {}
  return fields
    .map((f) => {
      const v = values[f.id]
      if (v === undefined || v === '') return null
      if (f.kind === 'pickOne') return f.options?.find((o) => o.id === v)?.label ?? v
      if (f.kind === 'toggle') return v === 'true' ? `${f.label}: yes` : `${f.label}: no`
      return v
    })
    .filter((v): v is string => v !== null)
    .join(' · ')
}

export type AskState = { state: 'open' } | { state: 'answered'; answer: Answer } | { state: 'expired' }

/** Answered wins over expired: a choice answered in time stays answered after `until`. */
export function askState(b: { answered?: Answer | null; until?: number | null }, now: number | undefined): AskState {
  if (b.answered) return { state: 'answered', answer: b.answered }
  return isExpired(b.until, now) ? { state: 'expired' } : { state: 'open' }
}

/** The form's starting values: each field's own `value`, a toggle "false", a pickOne unset (the person picks). */
export function initialValues(fields: RField[]): Record<string, string> {
  const out: Record<string, string> = {}
  for (const f of fields) out[f.id] = f.value ?? (f.kind === 'toggle' ? 'false' : '')
  return out
}

/** A value in the form the Field doc names: date YYYY-MM-DD, time HH:MM, number a decimal string, toggle "true"/"false". Anything else is the empty string. */
export function cleanValue(f: RField, raw: string): string {
  switch (f.kind) {
    case 'date':
      return /^\d{4}-\d{2}-\d{2}$/.test(raw) ? raw : ''
    case 'time':
      return /^([01]\d|2[0-3]):[0-5]\d$/.test(raw) ? raw : ''
    case 'number':
      return /^-?\d+(\.\d+)?$/.test(raw.trim()) ? raw.trim() : ''
    case 'toggle':
      return raw === 'true' ? 'true' : 'false'
    case 'pickOne':
      return f.options?.some((o) => o.id === raw) ? raw : ''
    default:
      return raw
  }
}

export const missingRequired = (fields: RField[], values: Record<string, string>): boolean =>
  fields.some((f) => f.required && f.kind !== 'toggle' && cleanValue(f, values[f.id] ?? '') === '')

/** One character for a letter tile. */
export const letterOf = (s: string | null | undefined): string => Array.from((s ?? '').trim())[0]?.toUpperCase() ?? '?'
