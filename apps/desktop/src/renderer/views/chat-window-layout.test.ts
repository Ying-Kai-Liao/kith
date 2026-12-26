import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const css = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')

/** The declarations of every rule whose selector list names `selector`. */
function rulesFor(source: string, selector: string): string[] {
  const out: string[] = []
  for (const m of source.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (m[1].split(',').some((s) => s.trim().replace(/\s+/g, ' ') === selector)) out.push(m[2])
  }
  return out
}

// The main pane (.detail) is a plain box, not a flex column. A page in it that scrolls an inner region needs the pane's
// height, or it grows to its content and .detail's overflow: hidden clips it with nothing to scroll (the Mac Feed and
// Work could not be scrolled, Dec 2026).
for (const [view, scroll, file] of [
  ['fd', 'fd-scroll', './feed/feed.css'],
  ['wk', 'wk-scroll', './work/work.css'],
  ['pj', 'pj-scroll', './project/project.css'],
] as const) {
  test(`.${view}-view takes the main pane's height so .${scroll} scrolls`, () => {
    const pane = rulesFor(css('./chat-window.css'), `.detail > .${view}-view`)
    assert.ok(pane.some((d) => /(^|;)\s*height:\s*100%/.test(d)), `.detail > .${view}-view needs height: 100% in chat-window.css`)
    const inner = rulesFor(css(file), `.${scroll}`)
    assert.ok(inner.some((d) => /overflow-y:\s*auto/.test(d) && /min-height:\s*0/.test(d)), `.${scroll} needs overflow-y: auto and min-height: 0`)
  })
}
