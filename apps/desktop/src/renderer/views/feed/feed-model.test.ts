import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ago, attachmentOf, linkCaption, mergeItems, openableUrl, runItems } from './feed-model.ts'

const file = { id: 'f1', name: 'review.html', size: 10 }

test('an attachment is read by its type; an unknown or broken one is the plain card', () => {
  assert.deepEqual(attachmentOf({ attachment: { type: 'page', file, shot: null } }), { type: 'page', file, shot: null })
  assert.deepEqual(attachmentOf({ attachment: { type: 'number', value: 3, unit: 'PRs', delta: -1 } }), { type: 'number', value: 3, unit: 'PRs', delta: -1 })
  assert.deepEqual(attachmentOf({ attachment: { type: 'link', url: 'https://a.b/c' } }), { type: 'link', url: 'https://a.b/c' })
  assert.deepEqual(attachmentOf({ attachment: { type: 'blocks', blocks: [{}], twin: 't' } }), { type: 'blocks', blocks: [{}], twin: 't' })
  assert.equal(attachmentOf({ attachment: { type: 'hologram' } }).type, 'none')
  assert.equal(attachmentOf({ attachment: { type: 'file', file: { id: 1 } } }).type, 'none')
  assert.equal(attachmentOf({ attachment: null }).type, 'none')
  assert.equal(attachmentOf({}).type, 'none')
})

test('merged PRs and runs skip items that are not in the shape', () => {
  assert.deepEqual(mergeItems({ items: [{ id: 2001, title: 'Room turn wedge' }, { id: 5 }, 'x'] }), [{ id: '2001', title: 'Room turn wedge' }])
  assert.deepEqual(runItems({ items: [{ id: 'r1', at: 1, ok: false }, { id: 'r2', at: 0, ok: true }, {}] }), [false, true])
})

test('only https links open', () => {
  assert.equal(openableUrl('https://example.com/a'), 'https://example.com/a')
  assert.equal(openableUrl('http://example.com'), null)
  assert.equal(openableUrl('javascript:alert(1)'), null)
  assert.equal(linkCaption('https://github.com/x/y'), 'github.com')
})

test('ago is short', () => {
  const now = 10_000_000_000
  assert.equal(ago(now - 5_000, now), 'now')
  assert.equal(ago(now - 125_000, now), '2m')
  assert.equal(ago(now - 3 * 3_600_000, now), '3h')
  assert.equal(ago(now - 2 * 86_400_000, now), '2d')
})
