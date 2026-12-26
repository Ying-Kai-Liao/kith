import assert from 'node:assert/strict'
import { test } from 'node:test'
import { byProvider, isModelName, levelLabel, levelsFor, matchSegments, parseCatalog, searchModels } from './model-catalog.ts'

const levels = (...ids: string[]) => ids.map((id) => ({ id, name: id }))
const answer = {
  currentModelId: 'sonnet',
  effortLevels: levels('low', 'high', 'xhigh'),
  models: [
    { id: 'opus', name: 'Opus', options: [] },
    { id: 'sonnet', name: 'Sonnet', description: 'Everyday', options: [{ id: 'effort', category: 'thought_level', fromSession: true, values: levels('default', 'low', 'high') }] },
    { id: 'haiku', name: 'Haiku', options: [{ id: 'fast', values: levels('true') }] },
  ],
}

test("a model's levels are its own, the engine's when unsaid, and none when described without", () => {
  const c = parseCatalog(answer)
  assert.deepEqual(levelsFor(c, 'sonnet'), ['low', 'high'], 'default is no level')
  assert.deepEqual(levelsFor(c, 'opus'), ['low', 'high', 'xhigh'], 'options [] is unknown')
  assert.deepEqual(levelsFor(c, 'haiku'), [])
  assert.deepEqual(levelsFor(c, undefined), ['low', 'high'], "the engine's default model")
  assert.deepEqual(levelsFor(c, 'typed/id'), ['low', 'high', 'xhigh'])
  assert.equal(c.models[1]!.isDefault, true)
})

test('an engine with no levels, and a host from before them, have no effort', () => {
  for (const effortLevels of [[], undefined]) {
    const c = parseCatalog({ ...answer, effortLevels })
    for (const id of ['opus', 'sonnet', 'haiku', undefined]) assert.deepEqual(levelsFor(c, id), [])
  }
  assert.throws(() => parseCatalog({}), /did not list/)
  assert.deepEqual(parseCatalog({ models: [null, { name: 'no id' }, { id: 'a' }, { id: 'a' }] }).models.map((m) => m.name), ['a'])
})

test('provider ids group by provider, named as the engine names them', () => {
  const c = parseCatalog({
    models: [
      { id: 'anthropic/claude-opus', name: 'Anthropic/Claude Opus' },
      { id: 'openrouter/x/y:free', name: 'openrouter/x/y:free' },
      { id: 'anthropic/claude-sonnet', name: 'Claude Sonnet' },
    ],
  })
  assert.deepEqual(byProvider(c.models).map((g) => [g.provider, g.models.map((m) => m.name)]), [
    ['Anthropic', ['Claude Opus']],
    ['openrouter', ['x/y:free']],
    ['anthropic', ['Claude Sonnet']],
  ])
  assert.deepEqual(byProvider(parseCatalog(answer).models).map((g) => g.provider), [null])
})

test('search matches name, id, provider and effort level', () => {
  const c = parseCatalog(answer)
  const found = (q: string) => searchModels(c, q).map((h) => `${h.model.id}${h.effort ? `@${h.effort}` : ''}`)
  assert.deepEqual(found('opus high'), ['opus@high'])
  assert.deepEqual(found('extra'), ['opus@xhigh'])
  assert.deepEqual(found('o'), ['opus', 'sonnet'])
  assert.deepEqual(found('haiku high'), [], 'a level the model lacks')
  assert.deepEqual(found(' '), [])
  assert.deepEqual(matchSegments('Opus 5', 'op 5'), [{ text: 'Op', match: true }, { text: 'us ', match: false }, { text: '5', match: true }])
})

test('a typed id follows the host rule', () => {
  for (const ok of ['opus', 'claude-opus-4-1[1m]', 'openrouter/x/y:free', 'm'.repeat(200)]) assert.ok(isModelName(ok), ok)
  for (const bad of ['', '-x', '/a', 'a b', 'a..b', 'a;b', 'm'.repeat(201)]) assert.ok(!isModelName(bad), bad)
  assert.equal(levelLabel('xhigh'), 'Extra high')
  assert.equal(levelLabel('ultra'), 'Ultra')
})
