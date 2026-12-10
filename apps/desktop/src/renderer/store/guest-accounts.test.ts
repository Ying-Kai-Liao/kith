import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { GuestShare } from '../../shared/host-contract.gen.ts'
import { accountsPrivacyLine, agentRowLine, turnOffBody, turnOffTitle } from '../../shared/people-share.ts'
import { GuestAccountsModel, type GuestAccountsDeps } from './guest-accounts.ts'

function rig(shares: GuestShare[]) {
  const calls: string[] = []
  const deps: GuestAccountsDeps = {
    guestAccounts: async (agent) => ({ shares: shares.filter((s) => !agent || s.agent === agent) }),
    setGuestAccounts: async (agent, person, on) => {
      calls.push(`${agent} ${person} ${on}`)
      for (const s of shares) if (s.agent === agent && s.person === person) s.ownAccounts = on
      return { person, ownAccounts: on, dropped: 0 }
    },
  }
  return { model: new GuestAccountsModel(deps), calls }
}
const share = (over: Partial<GuestShare> = {}): GuestShare => ({ agent: 'designer', person: 'ben', ownAccounts: false, services: [], ...over })

test('the switch starts off and a set reloads the share', async () => {
  const { model, calls } = rig([share()])
  await model.load('designer')
  assert.equal(model.on('designer', 'ben'), false)
  assert.equal(await model.set('designer', 'ben', true), true)
  assert.deepEqual(calls, ['designer ben true'])
  assert.equal(model.on('designer', 'ben'), true)
})

test('turning it off asks only while the guest has an account in use', async () => {
  const { model } = rig([share({ ownAccounts: true, services: [] }), share({ agent: 'coder', ownAccounts: true, services: ['composio-googledrive'] }), share({ agent: 'pacer', ownAccounts: false, services: ['composio-googledrive'] })])
  await model.load()
  assert.equal(model.needsConfirmToTurnOff('designer', 'ben'), false)
  assert.equal(model.needsConfirmToTurnOff('coder', 'ben'), true)
  assert.equal(model.needsConfirmToTurnOff('pacer', 'ben'), false)
})

test('a host without the methods hides the switch', async () => {
  const model = new GuestAccountsModel({ guestAccounts: async () => { throw { message: 'unknown method' } }, setGuestAccounts: async () => ({ person: '', ownAccounts: false, dropped: 0 }) })
  await model.load()
  assert.equal(model.supported, false)
})

test('a failed set keeps the switch as the host has it and shows the host sentence', async () => {
  const { model } = rig([share()])
  await model.load()
  const failing = new GuestAccountsModel({ guestAccounts: async () => ({ shares: [share()] }), setGuestAccounts: async () => { throw { message: 'Try again in a moment.' } } })
  await failing.load()
  assert.equal(await failing.set('designer', 'ben', true), false)
  assert.equal(failing.error, 'Try again in a moment.')
  assert.equal(failing.on('designer', 'ben'), false)
})

test("Kai's copy never carries the guest's email and names the share", () => {
  const line = accountsPrivacyLine('Ben', 'designer', 'Studio Mac')
  assert.ok(line.includes('saved on Studio Mac') && line.includes('Composio account') && !line.includes('@'))
  assert.equal(turnOffTitle('designer', 'Ben'), "Stop designer using Ben's accounts?")
  assert.equal(turnOffBody('designer', 'Ben', 'Google Drive'), "designer stops reading Ben's Google Drive now. Ben stays connected and sees it's off.")
  assert.equal(agentRowLine('Can work', 'Ben', true), "Can work · Ben's accounts")
  assert.equal(agentRowLine('Can work', 'Ben', false), 'Can work')
})
