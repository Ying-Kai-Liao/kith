import mermaidURL from '../../../../../shared/page-host/vendor/mermaid.min.js?url'

// Draws ```mermaid fences as pictures with the bundled mermaid (apps/shared/page-host/vendor, the same build iOS
// draws with; MermaidRenderer.swift), one at a time, cached by source and light/dark.
//
// The diagram text comes from agents, invited people and outside bots, so:
// - nothing loads: mermaid is a file of the app, and it draws in a hidden frame of its own whose CSP is
//   `default-src 'none'`. mermaid lays a diagram out in a live page, where an image node or a CSS url() would be
//   fetched, and the app's own CSP lets https images through;
// - nothing of the diagram's runs: securityLevel "strict" with HTML labels off, and a diagram's own config (an init
//   directive or front matter) can't change any key in `secure`;
// - the chat shows an <img> of the SVG, never the SVG itself: an image runs no script, loads nothing and follows
//   no links, like the snapshot iOS shows.
// Anything that goes wrong (a parse error, a diagram too large, mermaid failing to load) is null, and the chat
// shows the code.

export type Diagram = { url: string; width: number; height: number }

type Mermaid = {
  initialize(config: object): void
  render(id: string, source: string): Promise<{ svg: string }>
}

/** Past these a fence stays code: a source mermaid would take long on, or a picture that would take a lot of memory. */
const MAX_SOURCE = 20_000
const MAX_SIDE = 4_000
const MAX_AREA = 3_000_000
const KEEP = 200
const TIMEOUT = 15_000

// The app's CSP applies in the frame too; this one narrows it to the one script.
const PAGE = `<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; style-src 'unsafe-inline'">
<body style="margin:0">`

const secure = ['secure', 'securityLevel', 'startOnLoad', 'maxTextSize', 'maxEdges', 'suppressErrorRendering',
  'htmlLabels', 'flowchart', 'theme', 'themeVariables', 'themeCSS', 'fontFamily', 'altFontFamily',
  'dompurifyConfig', 'deterministicIds', 'arrowMarkerAbsolute']

const drawn = new Map<string, Diagram | null>()
const drawing = new Map<string, Promise<Diagram | null>>()
let tail: Promise<unknown> = Promise.resolve()
let page: { frame: HTMLIFrameElement; mermaid: Promise<Mermaid | null> } | undefined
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
  // The web client's CSP requires Trusted Types, which refuses the frame below: its fences stay code.
  if (window.kith?.platform === 'web') return null
  const { frame, mermaid: loading } = (page ??= open())
  const mermaid = await loading
  if (!mermaid) {
    discard()
    return undefined
  }
  let timer: number | undefined
  try {
    mermaid.initialize({
      startOnLoad: false, securityLevel: 'strict', htmlLabels: false, flowchart: { htmlLabels: false },
      theme: dark ? 'dark' : 'default', fontFamily: '-apple-system, system-ui, sans-serif',
      suppressErrorRendering: true, secure,
    })
    const late = new Promise<never>((_, reject) => {
      timer = window.setTimeout(() => {
        // A diagram that hangs mermaid would hang the next one too: start again with a fresh frame.
        discard()
        reject(new Error('too slow'))
      }, TIMEOUT)
    })
    const { svg } = await Promise.race([mermaid.render(`kith-mermaid-${++n}`, source), late])
    return picture(svg)
  } catch {
    return null
  } finally {
    window.clearTimeout(timer)
    // What mermaid measures in and, on an error, may leave behind.
    frame.contentDocument?.body.replaceChildren()
  }
}

/** The SVG at its natural size as an image URL. */
function picture(svg: string): Diagram | null {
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
  return { url: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`, width, height }
}

/** The frame mermaid draws in, off screen but laid out (it measures text), with the bundled mermaid: a classic
 *  script (it sets `globalThis.mermaid`) from the app's own files. */
function open() {
  const frame = document.createElement('iframe')
  frame.setAttribute('aria-hidden', 'true')
  frame.tabIndex = -1
  frame.style.cssText = 'position:fixed;left:-10000px;top:0;width:800px;height:600px;border:0;visibility:hidden'
  const mermaid = new Promise<Mermaid | null>((resolve) => {
    frame.onload = () => {
      const script = frame.contentDocument!.createElement('script')
      script.src = new URL(mermaidURL, document.baseURI).href
      script.onload = () => resolve((frame.contentWindow as { mermaid?: Mermaid } | null)?.mermaid ?? null)
      script.onerror = () => resolve(null)
      frame.contentDocument!.head.append(script)
    }
  })
  frame.srcdoc = PAGE
  document.body.append(frame)
  return { frame, mermaid }
}

function discard() {
  page?.frame.remove()
  page = undefined
}
