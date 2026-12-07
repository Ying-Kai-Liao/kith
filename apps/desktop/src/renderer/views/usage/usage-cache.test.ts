import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { BotStore } from '../../store/bot-store'

test('usage cache: keeps the last answer per computer so a reopened page shows it at once', async () => {
  const { cached, remember } = await import('./usage-cache.ts')
  const a = {} as BotStore
  const b = {} as BotStore
  assert.equal(cached(a, 'report:month'), null)
  remember(a, 'report:month', { total: 5 })
  assert.deepEqual(cached(a, 'report:month'), { total: 5 })
  assert.equal(cached(a, 'report:week'), null)
  assert.equal(cached(b, 'report:month'), null)
  remember(a, 'report:month', { total: 6 })
  assert.deepEqual(cached(a, 'report:month'), { total: 6 })
})

test('usage cache: drops an older read that lands after a newer one', async () => {
  const { begin, cached, remember } = await import('./usage-cache.ts')
  const a = {} as BotStore
  const first = begin(a, 'k')
  const second = begin(a, 'k')
  remember(a, 'k', 'B', second)
  remember(a, 'k', 'A', first)
  assert.equal(cached(a, 'k'), 'B')
})

test('usage cache: counts an owner write as newest over a read still in flight', async () => {
  const { begin, cached, remember } = await import('./usage-cache.ts')
  const a = {} as BotStore
  const read = begin(a, 'k')
  remember(a, 'k', 'saved')
  remember(a, 'k', 'old', read)
  assert.equal(cached(a, 'k'), 'saved')
})
