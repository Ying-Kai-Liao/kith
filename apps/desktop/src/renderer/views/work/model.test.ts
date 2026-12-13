import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Topic, WorkPart } from '../project/model.ts'
import { liveWord, mergeWork, rowState } from './model.ts'

const topic = (id: string, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title: id, agents: [], kaiCount: 0, msgCount: 0, threadCount: 1, stops: [], updatedAt: 0, ...over }) as Topic
const part = (project: string | null, topics: Topic[], over: Partial<WorkPart> = {}): WorkPart =>
  ({ project: project ? { id: project, name: project.toUpperCase() } : null, topics, ...over }) as WorkPart
const ask = { text: 'Which one?', entryId: 'e', chat: 'c' }

test('a project on two computers is one group, its topics merged, asks first then newest', () => {
  const groups = mergeWork([
    { computerId: 'mac', sections: [part('kith', [topic('a', { updatedAt: 5 }), topic('b', { updatedAt: 9 })])] },
    { computerId: 'mini', sections: [part('kith', [topic('c', { updatedAt: 7 }), topic('d', { updatedAt: 1, ask })])] },
  ])
  assert.equal(groups.length, 1)
  assert.deepEqual(groups[0].rows.map((r) => `${r.computerId}:${r.topic.id}`), ['mini:d', 'mac:b', 'mini:c', 'mac:a'])
})

test('Not in a project goes last, whichever computer sent it first', () => {
  const groups = mergeWork([
    { computerId: 'mac', sections: [part(null, [topic('x')]), part('kith', [topic('a')])] },
    { computerId: 'mini', sections: [part('clients', [topic('b')])] },
  ])
  assert.deepEqual(groups.map((g) => g.project?.id ?? null), ['kith', 'clients', null])
})

test('a section with no topics is left out, and the kind and glance come from the first answer that has them', () => {
  const block = { id: 'g', type: 'unknown', fallback: '14 of 16 merged' } as unknown as NonNullable<WorkPart['glance']>[number]
  const groups = mergeWork([
    { computerId: 'mac', sections: [part('empty', []), part('kith', [topic('a')])] },
    { computerId: 'mini', sections: [part('kith', [topic('b')], { kind: { id: 'k', title: 'Release' }, glance: [block] } as Partial<WorkPart>)] },
  ])
  assert.equal(groups.length, 1)
  assert.equal(groups[0].kind, 'Release')
  assert.equal(groups[0].glanceFrom, 'mini')
  assert.equal(groups[0].glance.length, 1)
})

test('no sections, or a computer without Work, gives no groups', () => {
  assert.deepEqual(mergeWork([]), [])
  assert.deepEqual(mergeWork([{ computerId: 'mac', sections: [] }]), [])
})

test('a row is your turn with an ask, working with a live agent, done when every PR landed', () => {
  assert.equal(rowState(topic('a', { ask, lastLine: 'x' }), ['coder']).kind, 'turn')
  assert.deepEqual(rowState(topic('a', { lastLine: '3 PRs merged' }), ['coder']), { kind: 'working', live: 'coder is working', line: '3 PRs merged' })
  assert.equal(rowState(topic('a', { stops: [{ n: 1, state: 'merged' }, { n: 2, state: 'merged' }] }), []).kind, 'done')
  assert.equal(rowState(topic('a', { stops: [{ n: 1, state: 'merged' }, { n: 2, state: 'open' }] }), []).kind, 'idle')
})

test('the live line names one, two, or more agents', () => {
  assert.equal(liveWord(['a', 'a']), 'a is working')
  assert.equal(liveWord(['a', 'b']), 'a and b are working')
  assert.equal(liveWord(['a', 'b', 'c', 'd']), 'a, b and 2 more are working')
})
