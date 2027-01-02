import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { HostHealth } from '@shared/host-contract.gen'
import { agentsLine, cpuOf, diskOf, formatBytes, memoryOf, problems, rowStatus, shownProblems, stateOf, updatedAgo, type Dismissal } from './machine-health.ts'

const GB = 1e9
const data = { mount: '/System/Volumes/Data', name: 'Data', totalBytes: 500 * GB, freeBytes: 42 * GB, kith: ['machine', 'agents'] }
const health = (patch: Partial<HostHealth> = {}): HostHealth => ({
  at: 0,
  cpu: { percent: 38.4, cores: 10, load1: 104 },
  memory: { pressure: 'normal', usedBytes: 12 * GB, totalBytes: 16 * GB, swapUsedBytes: 3 * GB, swapTotalBytes: 4 * GB },
  disks: [data, { mount: '/', name: 'Other', totalBytes: 100 * GB, freeBytes: 1 * GB, kith: null }],
  gate: { running: 3, waiting: 2, blocked: null, maxRunning: 4 },
  claudeProcesses: 62,
  state: 'ok',
  holding: false,
  ...patch,
})

test('ok and unknown say nothing on a row', () => {
  assert.equal(rowStatus(health()), null)
  assert.equal(rowStatus(health({ state: null })), null)
  assert.equal(stateOf(health({ state: undefined })), 'unknown')
  assert.equal(rowStatus(null), null)
})

test('busy is grey, holding and low space are amber', () => {
  assert.deepEqual(rowStatus(health({ state: 'busy' })), { text: 'Busy', warning: false })
  assert.deepEqual(rowStatus(health({ state: 'busy', holding: true })), { text: 'Busy · 2 waiting', warning: true })
  assert.deepEqual(rowStatus(health({ state: 'lowDisk' })), { text: 'Low on space', warning: true })
})

test('overloaded, short on memory, and an ordinary queue', () => {
  const held = health({ state: 'busy', holding: true, gate: { running: 4, waiting: 3, blocked: 'slots', maxRunning: 4 } })
  assert.deepEqual(problems('Mini', held).map((p) => [p.title, p.detail]), [['Mini is overloaded', '62 Claude processes are running, so 3 agents are waiting to start.']])
  const mem = health({ state: 'busy', holding: true, gate: { running: 4, waiting: 3, blocked: 'memory', maxRunning: 4 } })
  assert.equal(problems('Mini', mem)[0].detail, '3 agents are waiting until memory frees up.')
  const queue = health({ state: 'ok', holding: true, gate: { running: 4, waiting: 3, blocked: 'slots', maxRunning: 4 } })
  assert.deepEqual(problems('Mini', queue), [])
  assert.deepEqual(problems('Mini', health({ state: 'busy' })), [])
})

test('low space names the lowest kith disk, and both problems come held first', () => {
  const low = health({ state: 'lowDisk', disks: [{ ...data, freeBytes: 4 * GB }] })
  assert.equal(problems('Mini', low)[0].detail, "4 GB left on Macintosh HD, where your agents keep their work.")
  const machine = health({ state: 'lowDisk', disks: [{ ...data, name: 'Ext', mount: '/Volumes/Ext', freeBytes: 4.2 * GB, kith: ['machine'] }] })
  assert.equal(problems('Mini', machine)[0].detail, '4.2 GB left on Ext, where Kith runs.')
  const both = health({ state: 'lowDisk', holding: true, gate: { running: 4, waiting: 1, blocked: 'memory', maxRunning: 4 }, disks: [data] })
  assert.deepEqual(problems('Mini', both).map((p) => p.kind), ['memory', 'space'])
})

test('bytes: decimal, no decimals from 10, TB from 1000 GB', () => {
  assert.equal(formatBytes(4.24 * GB), '4.2 GB')
  assert.equal(formatBytes(42.6 * GB), '43 GB')
  assert.equal(formatBytes(999 * GB), '999 GB')
  assert.equal(formatBytes(1000 * GB), '1 TB')
  assert.equal(formatBytes(2500 * GB), '2.5 TB')
})

test('detail lines', () => {
  assert.equal(agentsLine(health()), '3 running of 4 · 2 waiting')
  assert.equal(agentsLine(health({ gate: { running: 1, waiting: 0, maxRunning: 4 } })), '1 running of 4')
  assert.deepEqual(cpuOf(health()), { percent: 38.4, cores: 10, load1: 104 })
  assert.equal(memoryOf(health())?.line, '12 of 16 GB used')
  const tight = memoryOf(health({ memory: { pressure: 'warn', usedBytes: 15 * GB, totalBytes: 16 * GB, swapUsedBytes: 3 * GB } }))
  assert.equal(tight?.word, 'Tight')
  assert.equal(tight?.line, '15 of 16 GB used · 3 GB swap')
  const d = diskOf(health(), data)
  assert.equal(d.name, 'Macintosh HD')
  assert.equal(d.line, "42 GB free of 500 GB · Kith and your agents' work live here")
  assert.equal(diskOf(health(), { ...data, kith: ['machine'] }).line, '42 GB free of 500 GB · Kith runs here')
  assert.equal(updatedAgo(1000, 2000), 'Updated just now')
  assert.equal(updatedAgo(0, 12_000), 'Updated 12 s ago')
})

test('a dismissed problem stays hidden for its computer only', () => {
  const held = health({ state: 'busy', holding: true, gate: { running: 4, waiting: 3, blocked: 'memory', maxRunning: 4 } })
  const low = health({ state: 'lowDisk', disks: [{ ...data, freeBytes: 4 * GB }] })
  const all = problems('Mini', { ...held, state: 'lowDisk', disks: [{ ...data, freeBytes: 4 * GB }] })
  const dismissed: Dismissal[] = [{ computer: 'c1', kind: 'space', freeBytes: 4 * GB }]
  assert.deepEqual(shownProblems('c1', all, dismissed, low).shown.map((p) => p.kind), ['memory'])
  assert.deepEqual(shownProblems('c2', all, dismissed, low).shown.map((p) => p.kind), ['memory', 'space'])
})

test('a dismissed kind leaves the other kinds on the same computer showing', () => {
  const both = health({ state: 'lowDisk', holding: true, gate: { running: 4, waiting: 1, blocked: 'memory', maxRunning: 4 }, disks: [{ ...data, freeBytes: 4 * GB }] })
  const all = problems('Mini', both)
  const { shown } = shownProblems('c1', all, [{ computer: 'c1', kind: 'memory' }], both)
  assert.deepEqual(shown.map((p) => p.kind), ['space'])
})

test('low space comes back when free space falls below half of the dismissal', () => {
  const at = (free: number) => health({ state: 'lowDisk', disks: [{ ...data, freeBytes: free * GB }] })
  const dismissed: Dismissal[] = [{ computer: 'c1', kind: 'space', freeBytes: 4 * GB }]
  const still = shownProblems('c1', problems('Mini', at(2.5)), dismissed, at(2.5))
  assert.deepEqual(still.shown, [])
  assert.equal(still.dismissals, dismissed)
  const news = shownProblems('c1', problems('Mini', at(1.9)), dismissed, at(1.9))
  assert.deepEqual(news.shown.map((p) => p.kind), ['space'])
  assert.deepEqual(news.dismissals, [])
})

test('a problem seen to clear comes back when it returns', () => {
  const dismissed: Dismissal[] = [{ computer: 'c1', kind: 'memory' }]
  const clear = health({ state: 'ok' })
  const cleared = shownProblems('c1', [], dismissed, clear)
  assert.deepEqual(cleared.dismissals, [])
  const held = health({ state: 'busy', holding: true, gate: { running: 4, waiting: 3, blocked: 'memory', maxRunning: 4 } })
  assert.deepEqual(shownProblems('c1', problems('Mini', held), cleared.dismissals, held).shown.map((p) => p.kind), ['memory'])
})

test('offline, a failed call or an unknown state clears nothing', () => {
  const dismissed: Dismissal[] = [{ computer: 'c1', kind: 'memory' }, { computer: 'c1', kind: 'space', freeBytes: 4 * GB }]
  for (const h of [null, undefined, health({ state: null })]) {
    const r = shownProblems('c1', [], dismissed, h)
    assert.equal(r.dismissals, dismissed)
    assert.deepEqual(r.shown, [])
  }
})
