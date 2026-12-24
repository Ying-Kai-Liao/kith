import assert from 'node:assert/strict'
import { test } from 'node:test'
import { correctionTarget, suggestedAgents } from './chat-intent.ts'
import type { Bot, Entry } from '../../../shared/models.ts'

test('fresh chat lists only eligible agents', () => {
  const bots = [{ id: 'a' }, { builtin: true }, { kind: 'group' }, { botGuest: {} }, { needsKithAgent: true }] as unknown as Bot[]
  assert.deepEqual(suggestedAgents(bots).map((b) => b.id), ['a'])
})

test('steering targets a sent user message in this lane only, including its task root', () => {
  const row = (id: string, threadId: string | null, status = 'sent') => ({ id, kind: 'user', threadId, data: { status, task: id === 'root' } }) as Entry
  const entries = [row('first', null), row('root', null), row('other', 'elsewhere'), row('waiting', 'root', 'queued')]
  assert.equal(correctionTarget(entries, 'root'), 'root')
  assert.equal(correctionTarget(entries, null), 'first')
  assert.equal(correctionTarget(entries, 'empty'), null)
})
