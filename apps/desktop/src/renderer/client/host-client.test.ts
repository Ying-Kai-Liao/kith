import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

test('unrevokePerson calls the host method of that name with the person id', async () => {
  const { HostClient } = await import('./host-client.ts')
  const sent: unknown[][] = []
  const transport = { call: async (...args: unknown[]) => { sent.push(args); return {} }, stream: () => () => {} }
  await new HostClient(transport).unrevokePerson('sam')
  assert.deepEqual(sent, [['unrevokePerson', { personId: 'sam' }, 60_000]])
})

test('unrevokePerson passes the host refusal through', async () => {
  const { HostClient } = await import('./host-client.ts')
  const transport = { call: async () => { throw new Error('Sam was removed for good.') }, stream: () => () => {} }
  await assert.rejects(new HostClient(transport).unrevokePerson('sam'), /removed for good/)
})

test('kithSchedules reads every routine and the agents that failed', async () => {
  const { HostClient } = await import('./host-client.ts')
  const sent: unknown[][] = []
  const reply = { schedules: [{ id: 'daily-news', cron: '0 9 * * *', task: 'Read the news', paused: false, last_run: 5, last_status: 'done', next_run: 9, botId: 'b1', agent: 'sam' }, { nope: 1 }], errors: { b2: 'kith is down' }, fetchedAt: 7 }
  const transport = { call: async (...args: unknown[]) => { sent.push(args); return reply }, stream: () => () => {} }
  const listing = await new HostClient(transport).kithSchedules(true)
  assert.deepEqual(sent, [['kithSchedules', { refresh: true }, 60_000]])
  assert.equal(listing.routines.length, 1)
  assert.deepEqual(listing.routines[0], { id: 'daily-news', botId: 'b1', agent: 'sam', name: null, task: 'Read the news', cron: '0 9 * * *', trigger: null, tz: null, timeout: null, paused: false, lastRun: 5, lastStatus: 'done', nextRun: 9, source: null, followUp: null })
  assert.deepEqual(listing.errors, { b2: 'kith is down' })
})

test('kithScheduleSave sends the params as given and reads the host refusal', async () => {
  const { HostClient } = await import('./host-client.ts')
  const sent: unknown[][] = []
  const transport = { call: async (...args: unknown[]) => { sent.push(args); return { info: null, error: 'imported jobs cannot be edited' } }, stream: () => () => {} }
  const result = await new HostClient(transport).kithScheduleSave({ botId: 'b1', id: 'x-1', task: 't', cron: '0 9 * * *' })
  assert.deepEqual(sent, [['kithScheduleSave', { botId: 'b1', id: 'x-1', task: 't', cron: '0 9 * * *' }, 60_000]])
  assert.equal(result.error, 'imported jobs cannot be edited')
  assert.equal(result.routine, null)
})

test('kithRoutine and kithScheduleRuns call their host methods', async () => {
  const { HostClient } = await import('./host-client.ts')
  const sent: unknown[][] = []
  const transport = { call: async (...args: unknown[]) => { sent.push(args); return args[0] === 'kithScheduleRuns' ? { runs: [{ at: 3, status: 'failed' }, 'junk'] } : { info: { schedules: [{ id: 'x', paused: true }] } } }, stream: () => () => {} }
  const client = new HostClient(transport)
  const result = await client.kithRoutine('b1', 'x', 'pause')
  assert.equal(result.routine?.paused, true)
  const runs = await client.kithScheduleRuns('b1', 'x')
  assert.deepEqual(sent, [['kithSchedule', { botId: 'b1', id: 'x', op: 'pause' }, 60_000], ['kithScheduleRuns', { botId: 'b1', id: 'x', limit: 5 }, 60_000]])
  assert.deepEqual(runs.map((r) => [r.at, r.status]), [[3, 'failed']])
})

test('a routine says its cadence in words', async () => {
  const { cadenceWords, parseKithRoutine, newRoutineId } = await import('../views/routines/kith-routines.ts')
  const job = (extra: object) => parseKithRoutine({ id: 'a-b', task: 't', ...extra })!
  assert.equal(cadenceWords(job({ cron: '0 9 * * 1-5' })), 'Weekdays at 09:00')
  assert.equal(cadenceWords(job({ trigger: { type: 'interval', every: 7200 } })), 'Every 2 hours')
  assert.equal(cadenceWords(job({ trigger: { type: 'interval', every: 3600 } })), 'Every hour')
  assert.match(cadenceWords(job({ trigger: { type: 'once', at: Date.UTC(2026, 11, 3, 9) } })), /^Once, \d+ Dec \d\d:\d\d$/)
  assert.equal(newRoutineId('Morning summary!', 'ab12'), 'morning-summary-ab12')
})

test('a send from a room carries from {botId, rootId}, and a plain send has none', async () => {
  const { HostClient } = await import('./host-client.ts')
  const sent: unknown[][] = []
  const entry = { id: 'e', seq: 1, botId: 'owen', rev: 1, kind: 'user', turn: 1, data: {}, createdAt: 1, updatedAt: 1, aside: true }
  const transport = { call: async (...args: unknown[]) => { sent.push(args); return { entry } }, stream: () => () => {} }
  const client = new HostClient(transport)
  await client.send('owen', 'ship it', 'n1', null, null, [], false, null, null, null, null, null, { botId: 'egan', rootId: 'r7' })
  await client.send('owen', 'hi', 'n2', null, null)
  const body = (i: number) => sent[i]![1] as Record<string, unknown>
  assert.equal(sent[0]![0], 'send')
  assert.deepEqual(body(0).from, { botId: 'egan', rootId: 'r7' })
  assert.equal('from' in body(1), false)
  assert.equal('queueOnly' in body(1), false)
  await client.send('owen', 'later', 'n3', null, null, [], false, null, null, null, null, null, null, { queueOnly: true })
  await client.send('owen', 'correction', 'n4', null, null, [], false, null, null, null, null, null, null, { steerEntryId: 'running' })
  assert.equal(body(2).queueOnly, true)
  assert.equal(body(3).steerEntryId, 'running')
  assert.equal('queueOnly' in body(3), false)
})
