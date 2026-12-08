import frameURL from './mermaid-frame.html?url&no-inline'

// Draws ```mermaid fences as pictures with the bundled mermaid (apps/shared/page-host/vendor, the same build iOS
// draws with; MermaidRenderer.swift), one at a time, cached by source and light/dark.
//
// The diagram text comes from agents, invited people and outside bots, so:
// - drawing never holds the app up: mermaid runs in a hidden sandboxed frame (mermaid-frame.html), which Chromium
//   puts in a process of its own. Some layouts (mindmap, ER, class) take minutes well inside any size worth allowing,
//   so a late one has that process ended;
// - nothing loads: the frame's CSP is `default-src 'none'`. mermaid lays a diagram out in a live page, where an image
//   node or a CSS url() would be fetched, and the app's own CSP lets https images through;
// - nothing of the diagram's runs: securityLevel "strict" with HTML labels off, and a diagram's own config (an init
//   directive or front matter) can't change any key in `secure`;
// - the chat shows an <img> of the SVG, never the SVG itself: an image runs no script, loads nothing and follows
//   no links, like the snapshot iOS shows.
// Anything that goes wrong (a parse error, a diagram too large or too slow, mermaid failing to load) is null, and the
// chat shows the code.

export type Diagram = { url: string; width: number; height: number }

/** What the frame says: it is ready, mermaid is in it, or the diagram it drew (no svg: mermaid refused it). */
type Reply = { open?: boolean; loaded?: boolean; svg?: string }

/** Past these a fence stays code: a source not worth trying, or a picture that would take a lot of memory. */
const MAX_SOURCE = 20_000
const MAX_SIDE = 4_000
const MAX_AREA = 3_000_000
const KEEP = 200
/** How long the frame may take to load mermaid, and to draw one diagram (the browser check shortens `draw`). */
export const limits = { load: 10_000, draw: 10_000 }

const secure = ['secure', 'securityLevel', 'startOnLoad', 'maxTextSize', 'maxEdges', 'suppressErrorRendering',
  'htmlLabels', 'flowchart', 'theme', 'themeVariables', 'themeCSS', 'fontFamily', 'altFontFamily',
  'dompurifyConfig', 'deterministicIds', 'arrowMarkerAbsolute']

const drawn = new Map<string, Diagram | null>()
const drawing = new Map<string, Promise<Diagram | null>>()
let tail: Promise<unknown> = Promise.resolve()
/** The frame with mermaid loaded. */
let page: HTMLIFrameElement | undefined
let n = 0

const key = (source: string, dark: boolean) => (dark ? 'dark\n' : 'light\n') + source

/** The picture if it's drawn already (null: it can't be), so a row scrolled back into view shows it at once. */
export function cachedDiagram(source: string, dark: boolean): Diagram | null | undefined {
  return drawn.get(key(source, dark))
}

export function drawDiagram(source: string, dark: boolean): Promise<Diagram | null> {
  const k = key(source, dark)
  if (drawn.has(k)) return Promise.resolve(drawn.get(k)!)
  const running = drawing.get(k)
  if (running) return running
  const task = tail.then(() => draw(source, dark)).then((diagram) => {
    drawing.delete(k)
    // A mermaid that didn't load isn't the diagram's fault: it's tried again next time.
    if (diagram !== undefined) remember(k, diagram)
    return diagram ?? null
  })
  drawing.set(k, task)
  tail = task
  return task
}

function remember(k: string, diagram: Diagram | null) {
  drawn.set(k, diagram)
  if (drawn.size > KEEP) drawn.delete(drawn.keys().next().value!)
}

/** undefined: mermaid isn't there to ask. */
async function draw(source: string, dark: boolean): Promise<Diagram | null | undefined> {
  if (!source.trim() || source.length > MAX_SOURCE) return null
  // The web client has no way to end a frame's process, and its CSP requires Trusted Types: its fences stay code.
  if (window.kith?.platform === 'web') return null
  const frame = (page ??= await open())
  if (!frame) return undefined
  const config = {
    startOnLoad: false, securityLevel: 'strict', htmlLabels: false, flowchart: { htmlLabels: false },
    theme: dark ? 'dark' : 'default', fontFamily: '-apple-system, system-ui, sans-serif',
    suppressErrorRendering: true, secure,
  }
  const reply = await ask(frame, { id: `kith-mermaid-${++n}`, source, config }, limits.draw)
  if (!reply) {
    await discard(frame)
    return null
  }
  try {
    return reply.svg === undefined ? null : await picture(reply.svg)
  } catch {
    return null
  }
}

/** The SVG at its natural size as an image URL. */
async function picture(svg: string): Promise<Diagram | null> {
  // mermaid hands back HTML serialisation, which an image can't always read as XML (a diagram with a link, say):
  // parse it as HTML, in a document that loads and runs nothing, and write it out as XML.
  const el = new DOMParser().parseFromString(svg, 'text/html').querySelector('svg')
  if (!el) return null
  const box = (el.getAttribute('viewBox') ?? '').trim().split(/[\s,]+/).map(Number)
  const width = Math.ceil(box[2] ?? 0)
  const height = Math.ceil(box[3] ?? 0)
  if (!(width >= 1 && height >= 1 && width <= MAX_SIDE && height <= MAX_SIDE && width * height <= MAX_AREA)) return null
  el.removeAttribute('style')
  el.setAttribute('width', String(width))
  el.setAttribute('height', String(height))
  const text = new XMLSerializer().serializeToString(el)
  const url = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`
  // A label can hold characters XML can't (the escape codes of coloured terminal output): that picture is broken.
  return (await shows(url)) ? { url, width, height } : null
}

function shows(url: string) {
  return new Promise<boolean>((resolve) => {
    const img = new Image()
    img.onload = () => resolve(true)
    img.onerror = () => resolve(false)
    img.src = url
  })
}

/** The frame mermaid draws in, off screen but laid out (it measures text), with the bundled mermaid in it. */
async function open(): Promise<HTMLIFrameElement | undefined> {
  const frame = document.createElement('iframe')
  frame.setAttribute('sandbox', 'allow-scripts')
  frame.setAttribute('aria-hidden', 'true')
  frame.tabIndex = -1
  frame.style.cssText = 'position:fixed;left:-10000px;top:0;width:800px;height:600px;border:0;visibility:hidden'
  frame.src = new URL(frameURL, document.baseURI).href
  const opened = next(frame, limits.load)
  document.body.append(frame)
  try {
    // It can't read the app's files from its sandbox: it is handed mermaid's text.
    const { default: mermaid } = await import('../../../../../shared/page-host/vendor/mermaid.min.js?raw')
    if ((await opened) && (await ask(frame, { load: mermaid }, limits.load))?.loaded) return frame
  } catch {}
  await discard(frame)
  return undefined
}

function ask(frame: HTMLIFrameElement, message: object, ms: number) {
  const reply = next(frame, ms)
  // '*': a sandboxed frame has no origin to name.
  frame.contentWindow?.postMessage(message, '*')
  return reply
}

/** The frame's next message, or undefined after `ms`. */
function next(frame: HTMLIFrameElement, ms: number) {
  return new Promise<Reply | undefined>((resolve) => {
    const done = (reply?: Reply) => {
      window.clearTimeout(timer)
      window.removeEventListener('message', heard)
      resolve(reply)
    }
    const heard = (e: MessageEvent) => {
      if (e.source === frame.contentWindow) done(e.data as Reply)
    }
    const timer = window.setTimeout(done, ms)
    window.addEventListener('message', heard)
  })
}

/** A frame that didn't answer may be in a layout with minutes to go. Removing it doesn't stop that, and the next frame
 *  would wait in the same process: the main process ends it first, while the frame is still there to be found. */
async function discard(frame: HTMLIFrameElement) {
  try {
    await window.kith?.app?.stopDiagramFrame()
  } catch {}
  frame.remove()
  page = undefined
}
