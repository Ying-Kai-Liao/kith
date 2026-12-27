import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const css = readFileSync(new URL('./settings/settings-window.css', import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
const rule = (selector: string) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find((m) => m[1].trim() === selector)?.[2] ?? ''

// The sidebar is too narrow for a row of icon, text and button: the text shrank to one word a line under the button (Dec 2026).
test("the sidebar card's button has its own row and truncates a long computer name", () => {
  assert.match(rule('.settings-problem.stacked .styled-button'), /grid-column:\s*1 \/ -1/)
  assert.match(rule('.settings-problem.stacked .styled-button'), /max-width:\s*100%/)
  assert.match(rule('.settings-problem-action'), /text-overflow:\s*ellipsis/)
})
