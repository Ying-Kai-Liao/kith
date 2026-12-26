import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { receive } from '../../../shared/host-contract.gen.ts'
import { ago, asksOf, asOfWord, barAgents, choosePage, failedWord, footerLine, groupTopics, isStale, limitGroups, pageSections, pageTopics, projectsOf, type Page, type Topic, type WorkPart } from './model.ts'

const fixture = JSON.parse(readFileSync(new URL('../../../../../../serve/contract/host/fixtures/unknown/project-page-new-words.json', import.meta.url), 'utf8')) as { body: unknown }
const page = receive('ProjectPage', fixture.body) as Page

const topic = (id: string, over: Partial<Topic> = {}): Topic =>
  ({ id, kind: 'thread', title: id, agents: [], kaiCount: 0, msgCount: 0, threadCount: 1, stops: [], updatedAt: 0, ...over }) as Topic

test('a page from a newer host decodes, and only the sections this app draws are kept', () => {
  assert.equal(page.bound, true)
  assert.deepEqual(pageSections(page).map((s) => s.id), ['status'], 'shelf (unknown place), map (unknown source) and an empty one without words are skipped')
  assert.deepEqual(pageSections({ ...page, sections: [{ ...page.sections[3], empty: 'Nothing yet.' }] }).map((s) => s.id), ['later'], 'an empty section with words shows them')
  const glance = { ...page.sections[0], place: 'glance' as const }
  assert.deepEqual(pageSections({ ...page, sections: [glance] }), [], 'a glance section is Work\'s')
})

test('the page: the highest rev of the bound answers wins, the earlier computer on a tie, none is the unbound page', () => {
  const at = (rev: number, bound = true): Page => ({ ...page, rev, bound })
  assert.equal(choosePage([{ id: 'a', page: at(2) }, { id: 'b', page: at(5) }])?.id, 'b')
  assert.equal(choosePage([{ id: 'a', page: at(4) }, { id: 'b', page: at(4) }])?.id, 'a')
  assert.equal(choosePage([{ id: 'a', page: at(9, false) }, { id: 'b', page: at(1) }])?.id, 'b', 'unbound never beats bound')
  assert.equal(choosePage([{ id: 'a', page: null }, { id: 'b', page: at(1, false) }]), null)
  assert.equal(choosePage([]), null)
})

test('stale and failed words', () => {
  const now = new Date(2026, 11, 3, 12, 0).getTime()
  const fresh = { at: now - 1000, freshFor: 3_600_000 }
  const old = { at: new Date(2026, 11, 3, 9, 40).getTime(), freshFor: 3_600_000 }
  assert.equal(isStale(fresh, now), false)
  assert.equal(asOfWord(fresh, now), null)
  assert.equal(isStale(old, now), true)
  assert.match(asOfWord(old, now)!, /^as of .*40/)
  assert.equal(isStale({ at: 1, freshFor: null }, now), false, 'no freshFor, never stale')
  assert.match(asOfWord({ at: new Date(2026, 11, 2, 9, 40).getTime(), freshFor: 1 }, now)!, /^as of Yesterday /)
  assert.match(asOfWord({ at: new Date(2026, 10, 1).getTime(), freshFor: 1 }, now)!, /^as of (1 Nov|Nov 1)/)
  assert.equal(failedWord({ failedAt: null }, now), null)
  assert.equal(failedWord({ failedAt: now - 2 * 3_600_000 }, now), "Couldn't refresh · 2h ago")
  assert.equal(failedWord({ failedAt: now - 3 * 86_400_000 }, now), "Couldn't refresh · 3 d ago")
})

test('the footer is built from the kind and the filler', () => {
  assert.equal(footerLine({ ...page, kind: { id: 'k', title: 'Release' }, when: 'after each merge' }, 'coder'), 'Release template · coder fills it after each merge')
  assert.equal(footerLine({ ...page, kind: { id: 'k', title: 'Release' }, when: null }, 'coder'), 'Release template · coder fills it')
  assert.equal(footerLine({ ...page, kind: { id: 'k', title: 'Release' } }, null), 'Release template')
})

test('Projects: a row per project with topics; bound ones read kind and glance', () => {
  const sections = [
    { project: { id: 'kith', name: 'Kith' }, topics: [topic('a')], kind: { id: 'kith/release', title: 'Release' }, glance: [{ type: 'progress', id: 'g', fallback: '14 of 16 merged' }] },
    { project: { id: 'x', name: 'Taipei' }, topics: [topic('b'), topic('c')] },
    { project: { id: 'e', name: 'Empty' }, topics: [] },
    { project: null, topics: [topic('d')] },
    { project: { id: 'r', name: 'Bare' }, topics: [topic('f')], kind: { id: 'kith/release', title: 'Release' }, glance: [] },
  ] as unknown as WorkPart[]
  assert.deepEqual(projectsOf(sections).map((p) => [p.id, p.detail]), [['kith', 'Release · 14 of 16 merged'], ['x', '2 topics'], ['r', 'Release']])
})

test('the bar shows the filler first, then the newest speakers, three at most', () => {
  const topics = [topic('old', { agents: ['x'], updatedAt: 1 }), topic('new', { agents: ['b', 'c'], updatedAt: 9 })]
  assert.deepEqual(barAgents({ ...page, agent: 'coder' }, topics), ['coder', 'c', 'b'])
  assert.deepEqual(barAgents(null, topics), ['c', 'b', 'x'])
})

test('the unbound list groups as iOS does, searches, and cuts at the page size', () => {
  const now = 100 * 86_400_000
  const day = 86_400_000
  const topics = [
    topic('ask', { ask: { text: 'Ship it?', entryId: 'e', chat: 'c' }, updatedAt: now - 10 * day }),
    topic('recent', { updatedAt: now - day }),
    topic('stale', { updatedAt: now - 5 * day, staleAsk: 'old' }),
    topic('older', { updatedAt: now - 9 * day, title: 'Budget' }),
  ]
  const groups = groupTopics(topics, now)
  assert.deepEqual(groups.map((g) => [g.title, g.topics.map((t) => t.id)]), [['Your turn', ['ask']], ['Last 3 days', ['recent']], ['Earlier · 2', ['stale', 'older']]])
  assert.deepEqual(groupTopics(topics, now, 'ship').map((g) => g.topics.map((t) => t.id)), [['ask']], 'search reads the ask')
  assert.deepEqual(groupTopics(topics, now, 'nothing here'), [])
  assert.deepEqual(limitGroups(groups, 2).map((g) => g.topics.length), [1, 1])
  assert.deepEqual(asksOf(topics).map((a) => a.ask.text), ['Ship it?'])
  assert.deepEqual(pageTopics(topics).map((t) => t.id), ['ask', 'recent', 'stale', 'older'])
})

test('the time on a row, in iPhone words', () => {
  const now = 1000 * 86_400_000
  const at = (ms: number) => ago(now - ms, now)
  assert.deepEqual([at(0), at(59_999), at(60_000), at(3_599_999), at(3_600_000), at(86_399_999), at(86_400_000), at(14 * 86_400_000 - 1), at(14 * 86_400_000), at(30 * 86_400_000)],
    ['now', 'now', '1m', '59m', '1h', '23h', '1d', '13d', '2 wk', '4 wk'])
  assert.equal(ago(now + 5000, now), 'now', 'a clock that runs ahead')
  assert.equal(ago(0, now), '')
})
