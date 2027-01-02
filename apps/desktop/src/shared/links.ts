// What counts as a web link in a message, for every place that draws one. The iPhone follows the same cases
// (link-cases.json, read by both apps' tests). Pure.

export interface Link {
  /** The address as typed: what is shown and copied. */
  text: string
  /** What opens: always http or https, the scheme in lower case (the Mac's opener matches it that way). */
  href: string
  start: number
}

// An address ends at a space, a quote, an angle bracket, a backtick or Chinese punctuation.
const ADDRESS = /(?:https?:\/\/|www\.)[^\s<>"`、。！？，：；（）【】《》「」『』“”]*/giu

/** Sentence punctuation at the end stays outside, and so does a closing bracket the address didn't open. */
function trimmed(address: string): string {
  // How many more of each bracket close than open in what is left: counted once, then kept while trimming.
  const extra: Record<string, number> = { ')': 0, ']': 0, '}': 0 }
  for (const c of address) {
    if (c in extra) extra[c]!++
    else if (c === '(') extra[')']!--
    else if (c === '[') extra[']']!--
    else if (c === '{') extra['}']!--
  }
  let end = address.length
  while (end > 0) {
    const last = address[end - 1]!
    if (extra[last]! > 0) extra[last]!--
    else if (!".,;:!?'’".includes(last)) break
    end--
  }
  return address.slice(0, end)
}

export function findLinks(source: string): Link[] {
  const out: Link[] = []
  for (const match of source.matchAll(ADDRESS)) {
    const www = /^www\./i.test(match[0])
    // Not the middle of a word ("awww.so") and, for a bare "www.", not the tail of an email or a path.
    if ((www ? /[A-Za-z0-9_.@/-]/ : /[A-Za-z0-9_]/).test(source[match.index - 1] ?? '')) continue
    const text = trimmed(match[0])
    // Something has to follow the prefix: "https://" or "www." on its own is just words.
    if (!/^(?:https?:\/\/|www\.)[\p{L}\p{N}[]/iu.test(text)) continue
    const href = www ? `https://${text}` : text.replace(/^https?/i, (s) => s.toLowerCase())
    out.push({ text, href, start: match.index })
  }
  return out
}
