import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chipAria, chipTitle, parsePick, pickModel, usablePick } from './model-pick.ts'

const astra = { id: 'gpt-6', name: 'GPT-6' }

test('the chip reads engine, model and effort', () => {
  assert.equal(chipTitle(null, ''), 'Default model')
  assert.equal(chipAria(null, ''), 'Model: default. Change')
  assert.equal(chipTitle({ engine: 'codex' }, 'Codex'), 'Codex')
  const pick = { engine: 'codex', model: 'gpt-6', name: 'GPT-6', effort: 'high' }
  assert.equal(chipTitle(pick, 'Codex'), 'Codex · GPT-6 · High')
  assert.equal(chipAria(pick, 'Codex'), 'Model: Codex, GPT-6, High effort. Change')
  assert.equal(chipTitle({ engine: 'pi', model: 'x/typed' }, 'Pi'), 'Pi · x/typed')
})

test('a new model keeps the effort only when it has that level', () => {
  const before = { engine: 'codex', effort: 'high' }
  assert.equal(pickModel(before, 'codex', astra, ['high']).effort, 'high')
  assert.equal(pickModel(before, 'codex', astra, ['low']).effort, undefined)
  assert.equal(pickModel(before, 'codex', astra, ['low'], 'low').effort, 'low', 'a search hit carries its own')
  assert.deepEqual(pickModel(null, 'pi', { id: 'typed' }, []), { engine: 'pi', model: 'typed' })
})

test('broken or old stored text is Default', () => {
  for (const bad of [null, '', '{', '"codex"', '{}', '{"engine":"--x"}', 'null']) assert.equal(parsePick(bad), null, String(bad))
  assert.deepEqual(parsePick('{"engine":"codex","model":"a b","effort":"default","extra":1}'), { engine: 'codex' })
  assert.deepEqual(parsePick('{"engine":"codex","model":"gpt-6","name":"GPT-6","effort":"ultra"}'), { engine: 'codex', model: 'gpt-6', name: 'GPT-6', effort: 'ultra' })
})

test('a remembered engine that is gone or signed out is Default', () => {
  const pick = { engine: 'codex' }
  assert.equal(usablePick(pick, null, () => false), pick)
  assert.equal(usablePick(pick, [{ id: 'codex' }], () => false), pick)
  assert.equal(usablePick(pick, [{ id: 'claude' }], () => false), null)
  assert.equal(usablePick(pick, [{ id: 'codex' }], () => true), null)
})
