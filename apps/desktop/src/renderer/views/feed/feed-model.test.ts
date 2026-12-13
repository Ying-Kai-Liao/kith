import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { ago, attachmentOf, isQuestion, linkCaption, mergeItems, openableUrl, pageName, runItems } from './feed-model.ts'

const file = { id: 'f1', name: 'review.html', size: 10 }

test('an attachment is read by its type; an unknown or broken one is the plain card', () => {
  assert.deepEqual(attachmentOf({ attachment: { type: 'page', file, shot: null } }), { type: 'page', file, shot: null })
  assert.deepEqual(attachmentOf({ attachment: { type: 'number', value: 3, unit: 'PRs', delta: -1 } }), { type: 'number', value: 3, unit: 'PRs', delta: -1, tone: null })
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

test('a question is a permission entry the host names AskUserQuestion with two answers or more', () => {
  const entry = (data: object, kind = 'permission') => ({ kind, data }) as unknown as Entry
  const two = [{ optionId: 'a', name: 'A', kind: 'allow_once' }, { optionId: 'b', name: 'B', kind: 'allow_once' }]
  assert.equal(isQuestion(entry({ toolName: 'AskUserQuestion', options: two })), true)
  assert.equal(isQuestion(entry({ toolName: 'AskUserQuestion', options: two.slice(0, 1) })), false)
  assert.equal(isQuestion(entry({ options: two })), false)
  assert.equal(isQuestion(entry({ toolName: 'Bash', options: two })), false)
})

test('a number takes a tone only when the host sends one; a page is named by its file', () => {
  assert.equal((attachmentOf({ attachment: { type: 'number', value: 1, delta: -1, tone: 'good' } }) as { tone: string }).tone, 'good')
  assert.equal((attachmentOf({ attachment: { type: 'number', value: 1, delta: -1, tone: 'odd' } }) as { tone: unknown }).tone, null)
  assert.equal(pageName(file as never, 'Page'), 'review')
  assert.equal(pageName(null, 'Page'), 'Page')
})
