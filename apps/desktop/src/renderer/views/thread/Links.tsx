import type { MouseEvent, ReactNode } from 'react'
import { findLinks } from '../../../shared/links.ts'
import './links.css'

/**
 * A link out of a message. It always goes through the app's external-link opener (the browser on a Mac, a new tab with
 * no opener on the web), never this window; `rel` and `target` cover a middle click, which skips `onClick`.
 */
export function WebLink({ href, title, children }: { href: string; title?: string; children: ReactNode }) {
  return (
    <a
      href={href}
      title={title}
      className="md-link"
      target="_blank"
      rel="noopener noreferrer"
      onClick={(e) => {
        e.preventDefault()
        window.kith.app.openExternal(href)
      }}
    >
      {children}
    </a>
  )
}

/** Plain text with its web addresses as links, the rest untouched (never read as HTML). */
export function linked(text: string, key = 'l'): ReactNode[] {
  const out: ReactNode[] = []
  let from = 0
  for (const link of findLinks(text)) {
    if (link.start > from) out.push(text.slice(from, link.start))
    out.push(<WebLink key={`${key}${link.start}`} href={link.href}>{link.text}</WebLink>)
    from = link.start + link.text.length
  }
  if (from < text.length) out.push(text.slice(from))
  return out
}

/** "Copy link" and "Open link" for the message menu, when it was opened on a link. */
export function linkItems(href: string | null) {
  if (!href) return []
  return [
    { title: 'Copy link', icon: 'square.on.square', action: () => window.kith.app.copy(href) },
    { title: 'Open link', icon: 'arrow.up.right.square', action: () => window.kith.app.openExternal(href) },
  ]
}

/** The address of the link a right click (or the menu key) landed on. */
export const linkAt = (e: MouseEvent): string | null => (e.target as Element).closest?.('a.md-link')?.getAttribute('href') ?? null
