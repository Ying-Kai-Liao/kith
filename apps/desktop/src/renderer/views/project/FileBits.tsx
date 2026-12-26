// What Work's files line and the project page's Files rows share: the glyphs, a name shortened in its middle, the ring,
// the note about another computer's folder, and what a view needs from the app about a file.
import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import type { Opening } from '../../store/project-files'
import { fitStem, splitName, type FileItem, type Glyph } from './files'
import type { Who } from './ProjectPage'
import './files.css'

/** What the app knows about a listed file. */
export interface FileFacts {
  /** The agent whose folder it is in; none for the project's own folder, or an agent the app no longer has. */
  who?: Who
  /** The computer that holds it. */
  computer: string
  /** It is this Mac: it opens at once, and a folder opens in Finder. */
  here: boolean
  opening?: Opening
}

export interface FilesHost {
  facts: (project: string, file: FileItem) => FileFacts
  open: (project: string, file: FileItem) => void
}

/** A fetch shows nothing for this long, so a quick one never flashes. */
export const RING_AFTER_MS = 300

const PATHS: Record<Glyph | 'stack' | 'alert', string> = {
  doc: 'M7 3.5h6.5L18 8v12.5H7z M13.5 3.5V8H18 M9.5 12.5h6 M9.5 15.5h6',
  pic: 'M6 5h12a2.5 2.5 0 0 1 2.5 2.5v9A2.5 2.5 0 0 1 18 19H6a2.5 2.5 0 0 1-2.5-2.5v-9A2.5 2.5 0 0 1 6 5z M7.5 10a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0 M4 17.5l5-4.5 4 3.5 3-2.5 4.5 3.8',
  video: 'M6 5.5h12a2.5 2.5 0 0 1 2.5 2.5v8a2.5 2.5 0 0 1-2.5 2.5H6A2.5 2.5 0 0 1 3.5 16V8A2.5 2.5 0 0 1 6 5.5z M10.5 9.6v4.8l4-2.4z',
  audio: 'M5 10v4 M8.5 7v10 M12 4.5v15 M15.5 8v8 M19 10.5v3',
  page: 'M6 4.5h12A2.5 2.5 0 0 1 20.5 7v10a2.5 2.5 0 0 1-2.5 2.5H6A2.5 2.5 0 0 1 3.5 17V7A2.5 2.5 0 0 1 6 4.5z M3.5 9h17 M6.6 6.8h.01 M8.9 6.8h.01',
  folder: 'M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z',
  data: 'M9 4.5c-2 0-2.5 1-2.5 2.5v2.5c0 1.3-.8 2.5-2 2.5 1.2 0 2 1.2 2 2.5V17c0 1.5.5 2.5 2.5 2.5 M15 4.5c2 0 2.5 1 2.5 2.5v2.5c0 1.3.8 2.5 2 2.5-1.2 0-2 1.2-2 2.5V17c0 1.5-.5 2.5-2.5 2.5',
  stack: 'M9 3.5h5.5L18.5 7.5v10H9z M14.5 3.5v4h4 M6 7v13.5h9',
  alert: 'M3.5 12a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0 M12 7.8v5 M12 16.2h.01',
}

export function FileGlyph({ glyph, size, weight = 1.7, className }: { glyph: keyof typeof PATHS; size: number; weight?: number; className?: string }) {
  return (
    <svg className={className} width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={weight} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d={PATHS[glyph]} />
    </svg>
  )
}

export const Ring = () => <i className="fl-ring" role="img" aria-label="Getting it" />

/** A name in two parts inside a `data-fit` element: `useFitNames` writes the stem, shortened; the extension stays whole. */
export function FileName({ name, folder }: { name: string; folder: boolean }) {
  const { stem, ext } = splitName(name, folder)
  return (
    <>
      <span className="fl-stem" data-full={stem} />
      {ext ? <span className="fl-ext">{ext}</span> : null}
    </>
  )
}

/** Shortens every name under `root` that doesn't fit the width the layout gave it. */
function fitNames(root: HTMLElement) {
  const names = [...root.querySelectorAll<HTMLElement>('[data-fit]')]
  const stems = names.map((name) => name.querySelector<HTMLElement>('.fl-stem')!)
  names.forEach((name, i) => {
    name.style.width = name.style.flex = ''
    stems[i].textContent = stems[i].dataset.full ?? ''
  })
  // All widths first, then held: a shortened name must not give its room to the next one.
  const widths = names.map((name) => name.getBoundingClientRect().width)
  names.forEach((name, i) => {
    if (!widths[i] || name.dataset.fit !== 'held') return
    name.style.width = `${widths[i]}px`
    name.style.flex = 'none'
  })
  for (const stem of stems) {
    if (stem.scrollWidth <= stem.clientWidth) continue
    stem.textContent = fitStem(stem.dataset.full ?? '', (shown) => {
      stem.textContent = shown
      return stem.scrollWidth <= stem.clientWidth
    })
  }
}

/**
 * Fits the names after every render, when the width changes and once the font has loaded. A child that changes its own
 * width without its parent rendering calls the returned function.
 */
export function useFitNames(root: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    if (root.current) fitNames(root.current)
  })
  const width = useRef(0)
  // The root can come later than the hook (a section that was still empty), so this follows it.
  const element = root.current
  useEffect(() => {
    const now = root.current
    if (!now) return
    let alive = true
    const observer = new ResizeObserver(([entry]) => {
      if (entry.contentRect.width === width.current) return
      width.current = entry.contentRect.width
      fitNames(now)
    })
    observer.observe(now)
    void document.fonts.ready.then(() => alive && fitNames(now))
    return () => {
      alive = false
      observer.disconnect()
    }
  }, [root, element])
  return useCallback(() => {
    if (root.current) fitNames(root.current)
  }, [root])
}

/** Another computer's folder can't open from here: a click says where it is. Closes on a click elsewhere or Esc. */
export function FolderNote({ name, computer, left, onClose }: { name: string; computer: string; left?: number; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const outside = (e: PointerEvent) => !box.current?.contains(e.target as Node) && onClose()
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('pointerdown', outside, true)
    window.addEventListener('keydown', esc)
    return () => {
      window.removeEventListener('pointerdown', outside, true)
      window.removeEventListener('keydown', esc)
    }
  }, [onClose])
  return (
    <div ref={box} className="fl-note" role="status" style={left == null ? undefined : { left }}>
      <b>{`${name} is on ${computer}`}</b>
      <small>Folders open in Finder on the Mac that holds them.</small>
    </div>
  )
}
