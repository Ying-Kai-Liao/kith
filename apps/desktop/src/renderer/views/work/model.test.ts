import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Topic, WorkPart } from '../project/model.ts'
import type { Peek } from '../../../shared/handoff-peek.ts'
import {
  addHandoffs, expired, groupCount, groupEntries, handoffShows, handoffState, handoffTitle, liveWord, mergeWork, nameList, notShownWords,
  rowState, workBoard, workPhase, type ComputerRead,
} from './model.ts'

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

const peek = (id: string, over: Partial<Peek> = {}): Peek =>
  ({ id, state: 'working', brief: null, from: { agent: 'coder', person: null }, to: 'designer', crossed: false, thread: null, live: null, startedMs: 0, answeredMs: null, ...over }) as Peek

test('a handoff lands in its project, makes the group when it has no topics, and Not in a project stays last', () => {
  const groups = mergeWork([{ computerId: 'mac', sections: [part('kith', [topic('a')]), part(null, [topic('x')])] }])
  const out = addHandoffs(groups, [
    { peek: peek('h1'), computerId: 'mac', project: { id: 'kith', name: 'KITH' } },
    { peek: peek('h2'), computerId: 'mac', project: { id: 'clients', name: 'Clients' } },
    { peek: peek('h3'), computerId: 'mac', project: null },
  ])
  assert.deepEqual(out.map((g) => [g.project?.id ?? null, g.handoffs.map((h) => h.peek.id)]), [['kith', ['h1']], ['clients', ['h2']], [null, ['h3']]])
  assert.equal(groupCount(out[1]), '1 topic')
  assert.equal(groupCount(out[0]), '2 topics', 'a handoff counts with the topics')
  assert.equal(groups[0].handoffs.length, 0, 'the groups given are left alone')
})

test('topics and handoffs sort together: your turn first, then the newest', () => {
  const [g] = addHandoffs(
    mergeWork([{ computerId: 'mac', sections: [part('kith', [topic('old', { updatedAt: 1 }), topic('asked', { updatedAt: 2, ask })])] }]),
    [
      { peek: peek('new', { startedMs: 9 }), computerId: 'mac', project: { id: 'kith', name: 'KITH' } },
      { peek: peek('turn', { state: 'needsYou', startedMs: 0 }), computerId: 'mac', project: { id: 'kith', name: 'KITH' } },
    ],
  )
  assert.deepEqual(groupEntries(g).map((e) => (e.kind === 'topic' ? e.item.topic.id : e.item.peek.id)), ['asked', 'turn', 'new', 'old'])
})

const HOUR = 3_600_000
const DAY = 24 * HOUR
const now = new Date(2026, 11, 27, 12, 0).getTime()
const merged = [{ n: 1, state: 'merged' }]
const inProject = (id: string) => ({ id, name: id.toUpperCase() })

test('projects with an ask come first, then the newest; Not in a project last; rows your turn first', () => {
  const board = workBoard(mergeWork([{ computerId: 'mac', sections: [
    part(null, [topic('loose', { updatedAt: now, ask })]),
    part('quiet', [topic('q', { updatedAt: now - HOUR })]),
    part('asked', [topic('newer', { updatedAt: now - 2 * HOUR }), topic('turn', { updatedAt: now - 3 * DAY, ask })]),
    part('busy', [topic('b', { updatedAt: now - 1 })]),
  ] }]), now)
  assert.deepEqual(board.map((g) => g.project?.id ?? null), ['asked', 'busy', 'quiet', null])
  assert.deepEqual(board[0].entries.map((e) => (e.kind === 'topic' ? e.item.topic.id : '')), ['turn', 'newer'])
})

test('six rows, three under a glance; the header counts every topic', () => {
  const topics = (n: number) => Array.from({ length: n }, (_, i) => topic(`t${i}`, { updatedAt: now - i }))
  const glance = [{ id: 'g', type: 'progress', fallback: '1 of 2' }] as unknown as WorkPart['glance']
  const board = workBoard(mergeWork([{ computerId: 'mac', sections: [part('a', topics(9)), part('b', topics(5), { glance } as Partial<WorkPart>)] }]), now)
  assert.deepEqual(board.map((g) => [g.project?.id, g.entries.length, g.count]), [['a', 6, 9], ['b', 3, 5]])
})

test('a done topic leaves Work a day after its last change; asks and unfinished ones stay', () => {
  assert.equal(expired(topic('a', { stops: merged, updatedAt: now - DAY }), now), false)
  assert.equal(expired(topic('a', { stops: merged, updatedAt: now - DAY - 1 }), now), true)
  assert.equal(expired(topic('a', { stops: merged, updatedAt: now - 2 * DAY, ask }), now), false)
  assert.equal(expired(topic('a', { updatedAt: now - 30 * DAY }), now), false)
  const board = workBoard(mergeWork([{ computerId: 'mac', sections: [
    part('kith', [topic('live', { updatedAt: now }), topic('old', { stops: merged, updatedAt: now - 2 * DAY })]),
    part('over', [topic('gone', { stops: merged, updatedAt: now - 2 * DAY })]),
    part(null, [topic('x', { updatedAt: now }), topic('y', { stops: merged, updatedAt: now - 2 * DAY })]),
  ] }]), now)
  assert.deepEqual(board.map((g) => [g.project?.id ?? null, g.entries.length, g.count]), [['kith', 1, 2], [null, 1, 1]], 'a project with nothing left is left out; only a project, whose page lists them, counts the done ones')
})

test('a handoff is on Work only while it needs the owner or is being worked on', () => {
  assert.deepEqual(['sent', 'working', 'needsYou', 'done', 'stopped', 'unknown'].filter((state) => handoffShows(peek('h', { state: state as Peek['state'] }))), ['working', 'needsYou'])
  const board = workBoard(addHandoffs([], [
    { peek: peek('h1', { state: 'done' }), computerId: 'mac', project: inProject('kith') },
    { peek: peek('h2', { state: 'needsYou' }), computerId: 'mac', project: inProject('kith') },
  ]), now)
  assert.deepEqual(board.map((g) => [g.entries.length, g.count]), [[1, 1]])
})

test('a handoff row says what the agent said, never a tool row or who handed it over', () => {
  const said = (kind: 'text' | 'tool') => ({ kind, text: 'Two layouts are up.' })
  assert.deepEqual(handoffState(peek('h', { state: 'needsYou' }), 'designer'), { kind: 'turn', line: 'designer needs you' })
  assert.deepEqual(handoffState(peek('h', { state: 'needsYou', live: said('text') }), 'designer'), { kind: 'turn', line: 'Two layouts are up.' })
  assert.deepEqual(handoffState(peek('h', { live: said('tool') }), 'designer'), { kind: 'working', live: 'designer is working', line: '' })
  assert.equal(handoffTitle(peek('h', { brief: '\nDraw the empty Feed\nWith the icon.' }), 'designer'), 'Draw the empty Feed')
  assert.equal(handoffTitle(peek('h'), 'designer'), 'Handoff to designer')
})

test('an ask over three days old reads as asked, with no turn; a finished topic reads done', () => {
  const at = new Date(2026, 11, 21, 9, 0).getTime()
  const state = rowState(topic('a', { staleAsk: 'Cover photo?', updatedAt: at }), [], now)
  assert.equal(state.kind, 'stale')
  assert.equal(state.line, 'Asked Monday: Cover photo?')
  assert.equal(rowState(topic('a', { staleAsk: 'x', updatedAt: now - HOUR }), [], now).line, 'Asked earlier: x')
  assert.equal(rowState(topic('a', { staleAsk: 'x', updatedAt: now - 20 * DAY }), [], now).line, 'Asked Dec 7: x')
  assert.equal(rowState(topic('a', { staleAsk: 'x', stops: merged }), [], now).kind, 'done')
})

const read = (over: Partial<ComputerRead> = {}): ComputerRead => ({ id: 'mac', name: 'Mac mini', answered: false, failed: false, readAt: null, ...over })

test('loading until a computer answers; down when nothing was read and all are silent; rows stay when a read fails', () => {
  assert.equal(workPhase([read(), read()], 0), 'loading')
  assert.equal(workPhase([read({ failed: true }), read()], 0), 'loading')
  assert.equal(workPhase([read({ failed: true }), read({ failed: true })], 0), 'down')
  assert.equal(workPhase([read({ failed: true }), read({ answered: true })], 0), 'empty')
  assert.equal(workPhase([read({ answered: true, failed: true, readAt: now })], 0), 'empty')
  assert.equal(workPhase([read({ failed: true })], 2), 'list')
  assert.equal(workPhase([], 0), 'empty')
})

test('the strip names and the footer leave out what there is none of', () => {
  assert.equal(nameList(['designer']), 'designer')
  assert.equal(nameList(['designer', 'coder', 'architect', 'Jasmine']), 'designer, coder, architect and Jasmine')
  assert.equal(nameList(['a', 'b', 'c', 'd', 'e']), 'a, b, c and 2 more')
  assert.equal(notShownWords([{ agentRunsWithoutYou: 0, smallChats: 0 }]), null)
  assert.equal(notShownWords([{ agentRunsWithoutYou: 11, smallChats: 0 }, { agentRunsWithoutYou: 1, smallChats: 6 }]), 'Not shown: 12 agent runs without you · 6 small chats')
  assert.equal(notShownWords([{ agentRunsWithoutYou: 1, smallChats: 0 }]), 'Not shown: 1 agent run without you')
})
