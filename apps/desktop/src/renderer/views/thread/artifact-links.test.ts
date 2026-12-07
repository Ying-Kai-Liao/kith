import assert from 'node:assert/strict'
import { test } from 'node:test'
import { artifactLabel, artifactLinks } from './artifact-links.ts'

const URL1 = 'https://claude.ai/artifact/abc-123'
const URL2 = 'https://claude.ai/artifact/def_456'

test('a labelled link keeps its label in the text and gives the card its title', () => {
  const r = artifactLinks(`Here: [Sales report](${URL1})`)
  assert.deepEqual(r.links, [{ slug: 'abc-123', url: URL1, title: 'Sales report' }])
  assert.equal(r.text, `Here: [Sales report](${URL1})`)
})

test('a bare link in a sentence becomes the title as plain text; the fallback is "A page"', () => {
  const r = artifactLinks(`I made it at ${URL1}. Enjoy`)
  assert.equal(r.links[0]!.title, 'A page')
  assert.equal(r.text, 'I made it at A page. Enjoy')
})

test('a line holding only the URL is removed', () => {
  const r = artifactLinks(`Done.\n\n${URL1}\n\nBye`)
  assert.equal(r.text, 'Done.\n\nBye')
  assert.equal(r.links.length, 1)
})

test('the same slug twice is one card, and a label elsewhere names it', () => {
  const r = artifactLinks(`${URL1} and [Notes](${URL1}) and ${URL2}`)
  assert.deepEqual(r.links.map((l) => [l.slug, l.title]), [['abc-123', 'Notes'], ['def_456', 'A page']])
  assert.match(r.text, /^Notes and /)
})

test('other links and plain text are untouched', () => {
  const t = 'See https://example.com/artifact/x and https://claude.ai/chat/1'
  assert.deepEqual(artifactLinks(t), { links: [], text: t })
})

test('the accessible name', () => {
  assert.equal(artifactLabel('A page'), 'Claude artifact, A page, opens outside Kith')
})
