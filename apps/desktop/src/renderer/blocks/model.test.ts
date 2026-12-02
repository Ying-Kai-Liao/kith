// The block renderers' rules that need no drawing: folding, the tiny markdown, chart numbers, hrefs, ask states and form values.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Field } from '../../shared/blocks-contract.gen.ts'
import {
  askState,
  cleanValue,
  foldAt,
  foldText,
  fmtDuration,
  fmtY,
  initialValues,
  missingRequired,
  openable,
  parseMd,
  placeHolds,
  progressText,
  safeHref,
  shownRows,
} from './model.ts'

test('rows show what the page place says, read from the contract, and glance has no limit', () => {
  assert.equal(shownRows('page'), 6)
  assert.equal(shownRows('glance'), undefined)
  assert.equal(placeHolds('glance', 'metric'), true)
  assert.equal(placeHolds('glance', 'choice'), false)
  assert.equal(placeHolds('ask', 'form'), true)
  assert.equal(placeHolds('page', 'choice'), false)
})

test('text folds past foldAt and says how many lines are left', () => {
  assert.deepEqual(foldText('short'), { shown: 'short', hidden: 0 })
  const lines = Array.from({ length: 30 }, (_, i) => `line number ${i} with some words in it`).join('\n')
  const f = foldText(lines)
  assert.ok(f.shown.length <= foldAt)
  assert.equal(f.shown.split('\n').length + f.hidden, 30)
  const one = foldText('x'.repeat(foldAt + 50))
  assert.ok(one.shown.length <= foldAt + 1)
  assert.equal(one.hidden, 1)
})

test('markdown: paragraphs, bullets, bold, italic and code; a link or tag stays characters', () => {
  const md = parseMd('One **two** *three* `four`\n\n- a\n- b\n\n[x](https://e.com) <b>no</b>')
  assert.equal(md.length, 3)
  assert.deepEqual(md[0], { kind: 'p', inline: [{ kind: 'text', text: 'One ' }, { kind: 'bold', text: 'two' }, { kind: 'text', text: ' ' }, { kind: 'italic', text: 'three' }, { kind: 'text', text: ' ' }, { kind: 'code', text: 'four' }] })
  assert.equal(md[1]!.kind === 'ul' && md[1]!.items.length, 2)
  assert.equal(md[2]!.kind === 'p' && md[2]!.inline.length, 1)
})

test('chart numbers are the contract fmt: padded digits, a dot, a sign, prefix and suffix', () => {
  assert.equal(fmtY(188, 0, '$'), '$188')
  assert.equal(fmtY(1250, 2, '$'), '$12.50')
  assert.equal(fmtY(5, 2), '0.05')
  assert.equal(fmtY(-5, 1, null, '%'), '-0.5%')
})

test('only https hrefs open; an unknown or half-given target never does', () => {
  assert.ok(safeHref('https://claude.ai/x'))
  for (const bad of ['http://x.com', 'javascript:alert(1)', 'data:text/html,hi', 'file:///etc/passwd', 'notaurl', '', null, undefined]) assert.equal(safeHref(bad), undefined, String(bad))
  assert.equal(openable({ to: 'url', href: 'http://x.com' }), false)
  assert.equal(openable({ to: 'url', href: 'https://x.com' }), true)
  assert.equal(openable({ to: 'topic', ref: 'a' }), true)
  assert.equal(openable({ to: 'topic' }), false)
  assert.equal(openable({ to: 'unknown' as never, ref: 'a' }), false)
  assert.equal(openable(null), false)
})

test('progress reads as "14 of 16 merged"; durations as m:ss', () => {
  assert.equal(progressText(14, 16, 'merged'), '14 of 16 merged')
  assert.equal(progressText(1, 2), '1 of 2')
  assert.equal(fmtDuration(17), '0:17')
  assert.equal(fmtDuration(3725), '1:02:05')
})

test('an ask is open, answered or expired; answered wins; no clock means never expired', () => {
  assert.equal(askState({ until: 100 }, 99).state, 'open')
  assert.equal(askState({ until: 100 }, 100).state, 'expired')
  assert.equal(askState({ until: 100 }, undefined).state, 'open')
  assert.equal(askState({ answered: { at: 1, picked: ['o1'] }, until: 100 }, 200).state, 'answered')
})

test('form values leave in the Field doc formats', () => {
  const f = (kind: Field['kind'], extra: Partial<Field> = {}): Field => ({ id: 'a', label: 'A', kind, ...extra })
  assert.equal(cleanValue(f('date'), '2026-12-05'), '2026-12-05')
  assert.equal(cleanValue(f('date'), '5 Dec'), '')
  assert.equal(cleanValue(f('time'), '10:00'), '10:00')
  assert.equal(cleanValue(f('time'), '24:00'), '')
  assert.equal(cleanValue(f('number'), ' 12.5 '), '12.5')
  assert.equal(cleanValue(f('number'), '1e3'), '')
  assert.equal(cleanValue(f('toggle'), 'true'), 'true')
  assert.equal(cleanValue(f('toggle'), 'yes'), 'false')
  const pick = f('pickOne', { options: [{ id: 'x', label: 'X' }] })
  assert.equal(cleanValue(pick, 'x'), 'x')
  assert.equal(cleanValue(pick, 'y'), '')
  assert.deepEqual(initialValues([f('toggle'), { ...f('text'), id: 'b', value: 'hi' }]), { a: 'false', b: 'hi' })
  assert.equal(missingRequired([f('text', { required: true })], { a: '' }), true)
  assert.equal(missingRequired([f('toggle', { required: true })], { a: 'false' }), false)
})
