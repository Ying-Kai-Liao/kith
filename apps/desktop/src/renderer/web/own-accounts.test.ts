import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { MyAccounts } from '../../shared/host-contract.gen.ts'
import { OwnAccountsModel, WAIT_MS, type AccountsDeps } from './own-accounts.ts'

const DRIVE = 'composio-googledrive'
const allowed = (...agents: string[]): MyAccounts['agents'] => agents.map((agent) => ({ agent, allowed: true }))
const account = (state: MyAccounts['accounts'][number]['state'], usedBy: string[] = []): MyAccounts['accounts'][number] => ({ connector: DRIVE, name: 'Google Drive', state, usedBy })

/** A host that answers from `state`, and records what was asked. */
function rig(state: { data: MyAccounts }, over: Partial<AccountsDeps> = {}) {
  const log: string[] = []
  let clock = 0
  const deps: AccountsDeps = {
    myAccounts: async () => structuredClone(state.data),
    connect: async (c) => (log.push(`connect ${c}`), { url: 'https://accounts.example/signin' }),
    use: async (a, c, on) => void log.push(`use ${a} ${c} ${on}`),
    disconnect: async (c) => void log.push(`disconnect ${c}`),
    open: (url) => (log.push(`open ${url}`), true),
    now: () => clock,
    ...over,
  }
  return { model: new OwnAccountsModel(deps), log, advance: (ms: number) => void (clock += ms) }
}

test('Connect opens Google in a new tab and waits; the sign-in finishing sets Use with for each agent left on', async () => {
  const state = { data: { accounts: [], agents: allowed('designer', 'coder') } as MyAccounts }
  const { model, log } = rig(state)
  await model.beginConnect(DRIVE, ['designer'])
  assert.equal(model.phase.kind, 'waiting')
  assert.deepEqual(log, [`connect ${DRIVE}`, 'open https://accounts.example/signin'])
  state.data = { accounts: [account('connecting')], agents: allowed('designer', 'coder') }
  await model.tick()
  assert.equal(model.phase.kind, 'waiting')
  state.data = { accounts: [{ ...account('connected'), email: 'ben@example.com' }], agents: allowed('designer', 'coder') }
  await model.tick()
  assert.deepEqual(model.phase, { kind: 'done', connector: DRIVE, agents: ['designer'], failedUse: false })
  assert.deepEqual(log.slice(2), [`use designer ${DRIVE} true`])
})

test('an agent Kai switched off while signing in gets no Use call', async () => {
  const state = { data: { accounts: [], agents: allowed('designer', 'coder') } as MyAccounts }
  const { model, log } = rig(state)
  await model.beginConnect(DRIVE, ['designer', 'coder'])
  state.data = { accounts: [account('connected')], agents: [{ agent: 'designer', allowed: false }, { agent: 'coder', allowed: true }] }
  await model.tick()
  assert.deepEqual(log.filter((l) => l.startsWith('use')), [`use coder ${DRIVE} true`])
})

test('Kai turning every switch off mid-connect says so and stops polling', async () => {
  const state = { data: { accounts: [], agents: allowed('designer') } as MyAccounts }
  const { model } = rig(state)
  await model.beginConnect(DRIVE, ['designer'])
  state.data = { accounts: [], agents: [{ agent: 'designer', allowed: false }] }
  await model.tick()
  assert.equal(model.phase.kind, 'off')
  assert.equal(model.polling, false)
})

test("an abandoned sign-in (the host dropped it) is \"didn't finish\"", async () => {
  const state = { data: { accounts: [], agents: allowed('designer') } as MyAccounts }
  const { model } = rig(state)
  await model.beginConnect(DRIVE, ['designer'])
  await model.tick()
  assert.equal(model.phase.kind, 'failed')
})

test('a blocked tab shows a link, and Open again tries once more', async () => {
  const state = { data: { accounts: [], agents: allowed('designer') } as MyAccounts }
  let allow = false
  const { model } = rig(state, { open: () => allow })
  await model.beginConnect(DRIVE, ['designer'])
  assert.equal(model.phase.kind === 'waiting' && model.phase.blocked, true)
  allow = true
  model.reopen()
  assert.equal(model.phase.kind === 'waiting' && model.phase.blocked, false)
})

test('waiting past ten minutes stops polling and says it is taking long', async () => {
  const state = { data: { accounts: [], agents: allowed('designer') } as MyAccounts }
  const { model, advance } = rig(state)
  await model.beginConnect(DRIVE, ['designer'])
  assert.equal(model.polling, true)
  advance(WAIT_MS + 1)
  assert.equal(model.tooLong, true)
  assert.equal(model.polling, false)
})

test("the host's refusal (the limit of five an hour) shows as its own sentence", async () => {
  const state = { data: { accounts: [], agents: allowed('designer') } as MyAccounts }
  const { model } = rig(state, { connect: async () => { throw { message: 'That is five sign-ins in an hour. Try again later.' } } })
  await model.beginConnect(DRIVE, ['designer'])
  assert.deepEqual(model.phase, { kind: 'refused', text: 'That is five sign-ins in an hour. Try again later.' })
})

test('quick Use toggles: one call at a time, the last wish wins', async () => {
  const state = { data: { accounts: [account('connected', ['designer'])], agents: allowed('designer') } as MyAccounts }
  const calls: boolean[] = []
  const releases: (() => void)[] = []
  const { model } = rig(state, { use: (_a, _c, on) => (calls.push(on), new Promise<void>((r) => releases.push(r))) })
  const first = model.setUse('designer', DRIVE, false)
  void model.setUse('designer', DRIVE, true)
  void model.setUse('designer', DRIVE, false)
  void model.setUse('designer', DRIVE, true)
  assert.equal(model.isOn('designer', DRIVE), true)
  assert.deepEqual(calls, [false])
  releases[0]!()
  await new Promise((r) => setImmediate(r))
  // The three quick presses after the first are one more call: the last wish.
  assert.deepEqual(calls, [false, true])
  releases[1]!()
  await first
  assert.equal(calls.length, 2)
  assert.equal(model.isOn('designer', DRIVE), true)
})

test('Disconnect calls the host, reloads and shows the toast; a refusal shows its sentence', async () => {
  const state = { data: { accounts: [account('connected')], agents: allowed('designer') } as MyAccounts }
  const { model, log } = rig(state)
  state.data = { accounts: [], agents: allowed('designer') }
  assert.equal(await model.disconnect(DRIVE), true)
  assert.equal(model.toast, 'Disconnected. The sign-in is deleted.')
  assert.deepEqual(log, [`disconnect ${DRIVE}`])
  const bad = rig(state, { disconnect: async () => { throw { message: 'Try again in a moment.' } } })
  assert.equal(await bad.model.disconnect(DRIVE), false)
  assert.equal(bad.model.error, 'Try again in a moment.')
})

test('a guest the owner removed while on the page reads as gone, not as an error', async () => {
  const { model } = rig({ data: { accounts: [], agents: [] } }, { myAccounts: async () => { throw { message: "This isn't available to this account." } } })
  await model.refresh()
  assert.equal(model.gone, true)
  assert.equal(model.error, null)
})
