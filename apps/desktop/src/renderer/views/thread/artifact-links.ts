// claude.ai artifact links in an agent's message: the page cards under the text, and the text
// without the bare URLs. Client-side only, so older messages get cards too. Nothing here fetches
// claude.ai: the title is the Markdown label or "A page", never the slug or the URL.

export type ArtifactLink = { slug: string; url: string; title: string }

export const FALLBACK_TITLE = 'A page'

const URL_SOURCE = String.raw`https?:\/\/(?:www\.)?claude\.ai\/artifact\/[^\s)<>\]]+`
const LINK = new RegExp(String.raw`\[([^\]]+)\]\((${URL_SOURCE})\)|(${URL_SOURCE})`, 'gi')
// A line of just the URL, with at most a bullet and a short label like "Page:" before it.
const ONLY_URL = new RegExp(`^\\s*(?:[-*•]\\s+)?(?:[A-Za-z ]{1,20}:\\s*)?(${URL_SOURCE})\\s*$`, 'i')
const TRAILING_URL = new RegExp(`(?:^|\\s)(${URL_SOURCE})$`, 'i')

function slugOf(url: string): string | null {
  const m = /\/artifact\/([A-Za-z0-9_-]+)/i.exec(url)
  return m ? m[1]! : null
}

// A sentence's closing punctuation is not part of the URL.
function trimUrl(raw: string): { url: string; rest: string } {
  const url = raw.replace(/[.,;:!?'"]+$/, '')
  return { url, rest: raw.slice(url.length) }
}

/** Each unique artifact link in order (by slug), and the text with bare URLs swapped for the title or dropped. */
export function artifactLinks(text: string, streaming = false): { links: ArtifactLink[]; text: string } {
  // While the text is still streaming, a bare URL at its end may be cut off: leave it out until more follows.
  if (streaming) {
    const tail = TRAILING_URL.exec(text)
    if (tail) {
      const at = text.length - tail[1]!.length
      const head = artifactLinks(text.slice(0, at))
      return { links: head.links, text: head.links.length ? `${head.text} ${tail[1]}` : text }
    }
  }
  const bySlug = new Map<string, ArtifactLink>()
  for (const m of text.matchAll(LINK)) {
    const url = trimUrl(m[2] ?? m[3]!).url
    const slug = slugOf(url)
    if (!slug) continue
    const label = m[1]?.trim()
    const seen = bySlug.get(slug)
    if (!seen) bySlug.set(slug, { slug, url, title: label || FALLBACK_TITLE })
    else if (label && seen.title === FALLBACK_TITLE) seen.title = label
  }
  if (!bySlug.size) return { links: [], text }
  const out: string[] = []
  for (const line of text.split('\n')) {
    const only = ONLY_URL.exec(line)
    if (only && !trimUrl(only[1]!).rest) continue
    out.push(line.replace(LINK, (whole, label: string | undefined, _a: string, bare: string | undefined) => {
      if (label !== undefined) return whole
      const { url, rest } = trimUrl(bare!)
      const slug = slugOf(url)
      return (slug ? bySlug.get(slug)!.title : url) + rest
    }))
  }
  return { links: [...bySlug.values()], text: out.join('\n').replace(/\n{3,}/g, '\n\n').trim() }
}

export function artifactLabel(title: string): string {
  return `Claude artifact, ${title}, opens outside Kith`
}
