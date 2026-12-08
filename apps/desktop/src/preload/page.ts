// The page window's only preload (main/page-host.ts): `window.kithPage`, nothing of the app's own bridge. The page calls
// `openDiagram(msg)` when a diagram is tapped; the viewer is built here, in a closed shadow root, so the page's scripts
// can't reach it, and the svg is shown as an image so nothing inside it can run.
import { contextBridge, ipcRenderer } from 'electron'
import { clampZoom, fitScale } from '../shared/page-host'

interface DiagramMessage { svg: string; title: string; dark: boolean }
const MAX_SVG = 8_000_000

let close: (() => void) | null = null
let act: ((what: 'in' | 'out' | 'fit') => void) | null = null

function openDiagram(msg: DiagramMessage) {
  if (!msg || typeof msg.svg !== 'string' || msg.svg.length > MAX_SVG) return
  close?.()
  const dark = msg.dark === true
  const ground = dark ? '#0A0A0A' : '#FFFFFF'
  const ink = dark ? '#F2F2F2' : '#111111'
  const host = document.createElement('div')
  host.style.cssText = 'position:fixed;inset:0;z-index:2147483647'
  const root = host.attachShadow({ mode: 'closed' })
  const style = document.createElement('style')
  style.textContent = `
    :host { all: initial }
    .v { position: fixed; inset: 0; background: ${ground}; color: ${ink}; font: 600 13px -apple-system, system-ui, sans-serif; user-select: none; -webkit-user-select: none }
    .bar { position: absolute; top: 0; left: 0; right: 0; height: 44px; display: flex; align-items: center; justify-content: space-between; padding: 0 12px; z-index: 1; pointer-events: none }
    .bar > * { pointer-events: auto }
    button { all: unset; cursor: pointer; width: 28px; height: 28px; border-radius: 14px; text-align: center; line-height: 28px; font-size: 16px; background: ${dark ? '#262626' : '#EEEEEE'} }
    .chip { cursor: pointer; padding: 0 10px; height: 24px; line-height: 24px; border-radius: 12px; font-size: 12px; opacity: .7; background: ${dark ? '#262626' : '#EEEEEE'} }
    .title { position: absolute; left: 56px; right: 80px; text-align: center; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; pointer-events: none }
    .stage { position: absolute; inset: 0; overflow: hidden; cursor: grab }
    img { position: absolute; left: 50%; top: 50%; max-width: none; pointer-events: none }
  `
  const view = document.createElement('div')
  view.className = 'v'
  const bar = document.createElement('div')
  bar.className = 'bar'
  const x = document.createElement('button')
  x.textContent = '×'
  x.setAttribute('aria-label', 'Close')
  const title = document.createElement('div')
  title.className = 'title'
  title.textContent = typeof msg.title === 'string' ? msg.title : ''
  const chip = document.createElement('div')
  chip.className = 'chip'
  bar.append(x, title, chip)
  const stage = document.createElement('div')
  stage.className = 'stage'
  const img = document.createElement('img')
  stage.append(img)
  view.append(stage, bar)
  root.append(style, view)

  let natural = { w: 0, h: 0 }
  let zoom = 1
  let tx = 0
  let ty = 0
  const fit = () => fitScale(natural.w, natural.h, stage.clientWidth * 0.92, (stage.clientHeight - 44) * 0.92)
  const layout = () => {
    if (!natural.w) return
    const s = fit() * zoom
    img.style.width = `${natural.w * s}px`
    img.style.height = `${natural.h * s}px`
    img.style.transform = `translate(calc(-50% + ${tx}px), calc(-50% + ${ty + 22}px))`
    chip.textContent = `${Math.round(zoom * 100) / 100}×`
  }
  /** Zoom keeping the point under (cx, cy), measured from the stage centre, where it is. */
  const zoomAt = (next: number, cx = 0, cy = 0) => {
    const z = clampZoom(next)
    const k = z / zoom
    tx = cx - (cx - tx) * k
    ty = cy - (cy - ty) * k
    zoom = z
    if (z === 1) { tx = 0; ty = 0 }
    layout()
  }
  const toFit = () => { zoom = 1; tx = 0; ty = 0; layout() }
  const centre = (e: { clientX: number; clientY: number }) => [e.clientX - stage.clientWidth / 2, e.clientY - stage.clientHeight / 2] as const

  img.onload = () => {
    natural = { w: img.naturalWidth || 800, h: img.naturalHeight || 600 }
    layout()
  }
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(msg.svg)}`

  stage.addEventListener('wheel', (e) => {
    e.preventDefault()
    // A trackpad pinch arrives as a wheel with ctrlKey; a plain scroll pans.
    if (e.ctrlKey) zoomAt(zoom * Math.exp(-e.deltaY * 0.01), ...centre(e))
    else { tx -= e.deltaX; ty -= e.deltaY; layout() }
  }, { passive: false })
  let drag: { x: number; y: number } | null = null
  stage.addEventListener('pointerdown', (e) => { drag = { x: e.clientX, y: e.clientY }; stage.setPointerCapture(e.pointerId); stage.style.cursor = 'grabbing' })
  stage.addEventListener('pointermove', (e) => {
    if (!drag) return
    tx += e.clientX - drag.x
    ty += e.clientY - drag.y
    drag = { x: e.clientX, y: e.clientY }
    layout()
  })
  const release = () => { drag = null; stage.style.cursor = 'grab' }
  stage.addEventListener('pointerup', release)
  stage.addEventListener('pointercancel', release)
  stage.addEventListener('dblclick', (e) => (zoom > 1 ? toFit() : zoomAt(2.5, ...centre(e))))
  chip.addEventListener('click', toFit)
  const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); shut() } }
  const onResize = () => layout()
  const shut = () => {
    window.removeEventListener('keydown', onKey, true)
    window.removeEventListener('resize', onResize)
    host.remove()
    close = null
    act = null
  }
  x.addEventListener('click', shut)
  window.addEventListener('keydown', onKey, true)
  window.addEventListener('resize', onResize)
  close = shut
  act = (what) => (what === 'fit' ? toFit() : zoomAt(zoom * (what === 'in' ? 1.25 : 0.8)))
  document.documentElement.append(host)
}

// ⌘+ ⌘− ⌘0 come from the main process (it takes them before the app menu would).
ipcRenderer.on('kith-page:zoom', (_e, what: unknown) => {
  if (what === 'in' || what === 'out' || what === 'fit') act?.(what)
})

contextBridge.exposeInMainWorld('kithPage', { ready: (_msg?: unknown) => {}, openDiagram })
