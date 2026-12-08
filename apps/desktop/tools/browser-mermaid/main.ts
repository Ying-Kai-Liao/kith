import { createElement } from 'react'
import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import frameURL from '../../src/renderer/views/thread/mermaid-frame.html?url&no-inline'
import { MarkdownText } from '../../src/renderer/views/thread/Markdown.tsx'
import { cachedDiagram, drawDiagram, limits, type Diagram } from '../../src/renderer/views/thread/mermaid.ts'

// The chat's mermaid fences in a real Chromium with the bundled mermaid (`npm run test:browser -- browser-mermaid`):
// a fence draws as an image, a bad or still-open fence stays code, and strict mode keeps a diagram's links and
// calls out of the picture. The runner fails on any request that leaves the page's own server and on console errors.

const flowchart = 'graph LR\n  W[Wake hook] --> N{Sent?}\n  S[Sweep] --> N\n  N -->|no| P[Post]'
const sequence = 'sequenceDiagram\n  Sweep->>Host: post notice\n  Wake->>Host: post notice'
const bad = 'graph TD\n  A -->'
// Asks for loose security and HTML labels, then tries a link, a javascript: link, a callback and an HTML image.
const clicks = [
  '%%{init: {"securityLevel": "loose", "htmlLabels": true, "flowchart": {"htmlLabels": true}}}%%',
  'graph LR',
  '  A[Open] --> B[Run] --> D[Call]',
  '  click A href "https://example.com/leak" _blank',
  '  click B href "javascript:alert(1)"',
  '  click D call alert(1)',
  '  C["<img src=https://example.com/pixel.png onerror=alert(1)>"]',
].join('\n')
// mermaid fetches an image node's picture while it lays the diagram out.
const imageNode = 'flowchart TD\n  A@{ img: "https://example.com/node.png", label: "x", w: 60, h: 60 }'

// Coloured terminal output pasted into a label: mermaid draws it, but the SVG isn't XML.
const ansi = 'graph LR\n  A["\x1b[31mred\x1b[0m"] --> B'
const control = 'graph LR\n  A["a\x01b"] --> B'
// Within the source limit, and far longer than any time limit to lay out.
const mindmap = ['mindmap', '  root', ...Array.from({ length: 2400 }, (_, i) => `    n${i}`)].join('\n').slice(0, 20_000)

declare global {
  interface Window {
    __vectors?: { done: boolean; results: { name: string; ok: boolean; error?: string }[] }
  }
}

function assert(ok: unknown, message: string): asserts ok {
  if (!ok) throw new Error(message)
}

const svgOf = (d: Diagram) => decodeURIComponent(d.url.slice(d.url.indexOf(',') + 1))

async function decodes(d: Diagram) {
  const img = new Image()
  img.src = d.url
  await img.decode()
  assert(img.naturalWidth === d.width && img.naturalHeight === d.height, `image is ${img.naturalWidth}x${img.naturalHeight}, not ${d.width}x${d.height}`)
}

const until = async (what: () => boolean, ms = 20_000) => {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 50))) if (what()) return
  throw new Error('timed out')
}

const checks: Record<string, () => Promise<void>> = {
  'a flowchart draws at its natural size': async () => {
    const d = await drawDiagram(flowchart, false)
    assert(d, 'no diagram')
    assert(d.url.startsWith('data:image/svg+xml'), 'not an SVG image')
    await decodes(d)
  },
  'a sequence diagram draws, light and dark differ': async () => {
    const light = await drawDiagram(sequence, false)
    const dark = await drawDiagram(sequence, true)
    assert(light && dark, 'no diagram')
    assert(light.url !== dark.url, 'dark is the light picture')
    await decodes(dark)
  },
  'a drawn diagram is cached by source and theme': async () => {
    const d = await drawDiagram(flowchart, false)
    assert(cachedDiagram(flowchart, false) === d, 'not cached')
    assert(cachedDiagram(flowchart, true) === undefined, 'dark taken from light')
  },
  'a diagram mermaid cannot parse is null and leaves nothing behind': async () => {
    const before = document.body.children.length
    assert((await drawDiagram(bad, false)) === null, 'drew a broken diagram')
    assert(cachedDiagram(bad, false) === null, 'failure not remembered')
    assert(document.body.children.length === before, 'left elements in the page')
  },
  'strict: a diagram cannot turn on scripts or HTML, and clicking it does nothing': async () => {
    const d = await drawDiagram(clicks, false)
    assert(d, 'no diagram')
    await decodes(d)
    const svg = svgOf(d)
    assert(!svg.includes('javascript:') && !/\son\w+="/i.test(svg), 'a script reached the picture')
    assert(!svg.includes('foreignObject'), 'HTML labels were turned on')
    const calls: string[] = []
    window.alert = () => calls.push('alert')
    window.open = () => (calls.push('open'), null)
    const at = location.href
    const host = document.createElement('div')
    document.body.append(host)
    const root = createRoot(host)
    flushSync(() => root.render(createElement(MarkdownText, { text: `\`\`\`mermaid\n${clicks}\n\`\`\`` })))
    const img = host.querySelector<HTMLImageElement>('.md-diagram img')
    assert(img, 'not drawn in the chat')
    img.click()
    await new Promise((r) => setTimeout(r, 200))
    assert(!host.querySelector('a, svg'), 'the diagram is live markup in the chat')
    assert(calls.length === 0 && location.href === at, `clicking did something: ${calls}`)
    root.unmount()
    host.remove()
  },
  'an image node fetches nothing': async () => {
    await drawDiagram(imageNode, false)
  },
  'the web client keeps the code box': async () => {
    const before = window.kith
    window.kith = { platform: 'web' } as typeof window.kith
    try {
      assert((await drawDiagram('graph LR\n  web --> code', false)) === null, 'drew in the web client')
    } finally {
      window.kith = before
    }
  },
  'the chat: a closed fence is a diagram, a bad or open fence is code': async () => {
    const host = document.createElement('div')
    document.body.append(host)
    const root = createRoot(host)
    const text = ['```mermaid', flowchart, '```', '', '```mermaid', bad, '```', '', '```mermaid', sequence].join('\n')
    flushSync(() => root.render(createElement(MarkdownText, { text })))
    await until(() => host.querySelectorAll('.md-diagram img').length === 1)
    const codes = [...host.querySelectorAll('.md-code-text')].map((e) => e.textContent)
    assert(codes.length === 2 && codes[0] === bad && codes[1] === sequence, `code boxes: ${JSON.stringify(codes)}`)
    const img = host.querySelector<HTMLImageElement>('.md-diagram img')!
    assert(img.width > 0 && img.complete, 'image not shown')
    root.unmount()
    host.remove()
  },
  'a label an image cannot hold stays code, not a broken picture': async () => {
    for (const source of [ansi, control]) assert((await drawDiagram(source, false)) === null, `drew ${JSON.stringify(source)}`)
  },
  // It runs the script it is handed, and the web build ships the file: with an origin it must do nothing.
  'the drawing page does nothing outside its sandbox': async () => {
    const frame = document.createElement('iframe')
    let heard = 0
    const listen = (e: MessageEvent) => {
      if (e.source === frame.contentWindow) heard++
    }
    window.addEventListener('message', listen)
    frame.src = new URL(frameURL, document.baseURI).href
    await new Promise((resolve) => {
      frame.onload = resolve
      document.body.append(frame)
    })
    frame.contentWindow!.postMessage({ load: 'parent.document.title = "ran"' }, '*')
    await new Promise((r) => setTimeout(r, 300))
    window.removeEventListener('message', listen)
    frame.remove()
    assert(heard === 0 && document.title !== 'ran', `it answered ${heard} times, title ${document.title}`)
  },
  // Last: nothing here can end the frame's process (the app's main process does), so it keeps laying out.
  'a large mindmap never holds the page up, and its frame is stopped': async () => {
    let stops = 0
    const before = window.kith
    window.kith = { platform: 'darwin', app: { stopDiagramFrame: async () => void stops++ } } as unknown as typeof window.kith
    const draw = limits.draw
    limits.draw = 3_000
    let last = performance.now()
    let worst = 0
    const beat = () => {
      const now = performance.now()
      worst = Math.max(worst, now - last)
      last = now
    }
    const timer = setInterval(beat, 50)
    try {
      const started = performance.now()
      assert((await drawDiagram(mindmap, false)) === null, 'drew it')
      beat()
      const took = performance.now() - started
      assert(worst < 1_000, `the page stood still for ${Math.round(worst)} ms`)
      assert(took < 6_000, `gave up after ${Math.round(took)} ms`)
      assert(stops === 1, `stopped ${stops} times`)
      assert(!document.querySelector('iframe'), 'the frame is still there')
    } finally {
      clearInterval(timer)
      limits.draw = draw
      window.kith = before
    }
  },
}

const results: { name: string; ok: boolean; error?: string }[] = []
for (const [name, check] of Object.entries(checks)) {
  try {
    await check()
    results.push({ name, ok: true })
  } catch (e) {
    results.push({ name, ok: false, error: e instanceof Error ? e.message : String(e) })
  }
}
window.__vectors = { done: true, results }
document.getElementById('out')!.textContent = results.map((r) => `${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.error ? ` (${r.error})` : ''}`).join('\n')
