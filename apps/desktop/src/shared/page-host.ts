// The page host's pure rules (apps/shared/page-host, designer SPEC.md): what `kith-page://` serves, how a page's bytes are
// wrapped, and where a page window may navigate. The Electron wiring is main/page-host.ts.

export const PAGE_SCHEME = 'kith-page'
export const PAGE_PARTITION = 'kith-page'
/** The one origin that serves the host's own files; a page id never equals it. */
export const HOST_NAME = 'host'

/** The only files `kith-page://host/<file>` serves, with where they sit in apps/shared/page-host and their content type. */
export const HOST_FILES: Readonly<Record<string, { dir: '' | 'vendor'; type: string }>> = {
  'mermaid.min.js': { dir: 'vendor', type: 'text/javascript; charset=utf-8' },
  'marked.min.js': { dir: 'vendor', type: 'text/javascript; charset=utf-8' },
  'highlight.min.js': { dir: 'vendor', type: 'text/javascript; charset=utf-8' },
  'page-host.js': { dir: '', type: 'text/javascript; charset=utf-8' },
  'page-host.css': { dir: '', type: 'text/css; charset=utf-8' },
}

export type PageRequest =
  | { kind: 'host'; file: string }
  | { kind: 'page'; id: string; file: string }
  | { kind: 'deny' }

/** A page id is a plain lowercase token, so it is a valid host name and can't be `host`. */
export const isPageId = (id: string) => /^p[a-z0-9]{8,64}$/.test(id)

/** `kith-page://<host>/<file>`: the host files from the allow-list, a known page's own files, nothing else. */
export function routePageURL(url: string, isKnownPage: (id: string) => boolean): PageRequest {
  let u: URL
  try { u = new URL(url) } catch { return { kind: 'deny' } }
  if (u.protocol !== `${PAGE_SCHEME}:` || u.username || u.password) return { kind: 'deny' }
  let file: string
  try { file = decodeURIComponent(u.pathname.replace(/^\/+/, '')) } catch { return { kind: 'deny' } }
  if (!file || file.includes('..') || file.includes('\\') || file.includes('\0')) return { kind: 'deny' }
  if (u.hostname === HOST_NAME) {
    return Object.hasOwn(HOST_FILES, file) ? { kind: 'host', file } : { kind: 'deny' }
  }
  return isPageId(u.hostname) && isKnownPage(u.hostname) ? { kind: 'page', id: u.hostname, file } : { kind: 'deny' }
}

/** The URL a page window loads for a page's own file. */
export const pageURL = (id: string, file: string) => `${PAGE_SCHEME}://${id}/${encodeURIComponent(file)}`

export type PageKind = 'html' | 'md'
export const pageKind = (name: string): PageKind | null =>
  /\.(html?|xhtml)$/i.test(name) ? 'html' : /\.(md|markdown)$/i.test(name) ? 'md' : null

/** UTF-8, else Latin-1 for a file that isn't valid UTF-8 (an old page written by a tool with another encoding). */
export function decodeText(bytes: Uint8Array): string {
  const start = bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf ? 3 : 0
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(start))
  } catch {
    return new TextDecoder('latin1').decode(bytes.subarray(start))
  }
}

const hostScript = (file: string) => `<script src="${PAGE_SCHEME}://${HOST_NAME}/${file}"></script>`

/** SPEC §1: prepended to a page's bytes. The doctype ends quirks mode for a fragment; a page's own later viewport wins. */
export const prelude = (css: string) =>
  '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">' +
  `<style id="kith-base">${css}</style>${hostScript('mermaid.min.js')}${hostScript('page-host.js')}`

export const escapeHTML = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')

/** The document the page window loads: the prelude, then the page (html) or the markdown shell (md). */
export function composePage(kind: PageKind, name: string, bytes: Uint8Array, css: string): string {
  const text = decodeText(bytes)
  if (kind === 'html') return prelude(css) + text
  const md = text.replace(/<\/script/gi, '<\\/script').replace(/<!--/g, '<\\!--')
  return `${prelude(css)}${hostScript('marked.min.js')}${hostScript('highlight.min.js')}<title>${escapeHTML(name)}</title><body><script type="text/markdown" id="kith-md">${md}</script>`
}

/** The window's title: the page's <title>, else a markdown file's first # heading, else the file name. */
export function pageTitle(kind: PageKind, name: string, bytes: Uint8Array): string {
  const text = decodeText(bytes.subarray(0, 64_000))
  const found = kind === 'html'
    ? /<title[^>]*>([\s\S]*?)<\/title>/i.exec(text)?.[1]
    : /^#\s+(.+?)\s*#*\s*$/m.exec(text.replace(/^---\n[\s\S]*?\n---\n/, ''))?.[1]
  const title = found?.replace(/<[^>]*>/g, '').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim()
  return title || name
}

/** SPEC §2: a page's own CDN copy of mermaid is cancelled so the bundled one stays. */
export const MERMAID_CDN_PATTERN = /mermaid(@[0-9.]+)?\/dist\/mermaid(\.esm)?(\.min)?\.m?js/
export const isMermaidCDN = (url: string) => MERMAID_CDN_PATTERN.test(url)

export type Navigation = 'allow' | 'external' | 'deny'

/** Where a page window may go: its own page's files; web links in the browser; nothing else (no app, file or other page). */
export function navigationFor(url: string, pageId: string): Navigation {
  let u: URL
  try { u = new URL(url) } catch { return 'deny' }
  if (u.protocol === `${PAGE_SCHEME}:`) return u.hostname === pageId && !u.username && !u.password ? 'allow' : 'deny'
  if (u.protocol === 'http:' || u.protocol === 'https:') return 'external'
  return 'deny'
}

/** IPv4 literals a page must not reach: this host, loopback, private, link-local and carrier-grade NAT ranges. */
function privateV4(host: string): boolean {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host)
  if (!m) return false
  const [a, b] = [Number(m[1]), Number(m[2])]
  return a === 0 || a === 10 || a === 127 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127)
}

function privateV6(host: string): boolean {
  if (host === '::' || host === '::1') return true
  if (/^f[cd]/.test(host) || /^fe[89ab]/.test(host)) return true
  // ::ffff:7f00:1 is how the URL parser spells an IPv4-mapped address.
  const mapped = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(host)
  if (mapped) {
    const hi = parseInt(mapped[1]!, 16)
    const lo = parseInt(mapped[2]!, 16)
    return privateV4(`${hi >> 8}.${hi & 255}.${lo >> 8}.${lo & 255}`)
  }
  return false
}

/** Hosts on this Mac or its network that a page's own script must not reach (https and wss only get this far). */
export function isLocalHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
  return host === 'localhost' || host.endsWith('.localhost') || host.endsWith('.local') || privateV4(host) || privateV6(host)
}

/** Every request the page session makes: our own scheme, data and blob, and https/wss to the public internet. */
export function requestAllowed(url: string): boolean {
  let u: URL
  try { u = new URL(url) } catch { return false }
  switch (u.protocol) {
    case `${PAGE_SCHEME}:`: case 'data:': case 'blob:': return true
    case 'https:': case 'wss:': return !isLocalHost(u.hostname) && !isMermaidCDN(url)
    default: return false
  }
}

/** A browser open needs a click or key in the page within this long before it. */
export const GESTURE_MS = 1000
export const gestureAllows = (lastGesture: number, now: number) => lastGesture > 0 && now >= lastGesture && now - lastGesture <= GESTURE_MS

/** The window title names where the page came from, so a page can't pass as the app's own. */
export const windowTitle = (title: string, source: string | null) => (source ? `${title} — ${source}` : title)

/** A listener that refuses a sender on the page session (applied to every ipcMain channel). */
export function refusingPages<E, A extends unknown[], R>(listener: (e: E, ...args: A) => R, isPage: (e: E) => boolean) {
  return (e: E, ...args: A): R => {
    if (isPage(e)) throw new Error('Refused: pages have no access to the app.')
    return listener(e, ...args)
  }
}

/** The diagram viewer's zoom rules: fitted on open, then 1x to 6x of the fit (SPEC §4). */
export const ZOOM_MIN = 1
export const ZOOM_MAX = 6
export const clampZoom = (z: number) => Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z))
/** The scale that shows a w x h diagram whole inside a box. */
export const fitScale = (w: number, h: number, boxW: number, boxH: number) => (w > 0 && h > 0 ? Math.min(boxW / w, boxH / h) : 1)
