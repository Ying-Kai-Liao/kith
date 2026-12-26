import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Contact } from '../../shared/cloud-contract.gen.ts'
import type { ShareAgentParams } from '../../shared/host-contract.gen.ts'
import { ShareModel, type ShareDeps } from './share-agents.ts'

const refusal = { status: 400, message: 'You removed Ben. Undo to share again.' }
const ended = (over: Partial<Contact> = {}): Contact => ({ contactId: 'ct_1', other: { userId: 'user_ben', name: 'Ben' }, role: 'inviter', epoch: 3, base: 1, live: false, mayUndo: true, ...over })

function rig(script: (n: number, p: ShareAgentParams) => unknown, contacts: Contact[] = [ended()]) {
  const calls: string[] = []
  const sent: ShareAgentParams[] = []
  let ids = 0
  const deps: ShareDeps = {
    shareAgent: async (p) => {
      sent.push(p)
      const out = script(sent.length, p)
      if (out instanceof Error || (out && typeof out === 'object' && 'status' in out)) throw out
      return { personId: 'ben', card: 'sc_x', sent: true }
    },
    unrevokePerson: async (u) => void calls.push(`unrevoke ${u}`),
    contacts: async () => contacts,
    undoEnd: async (id, epoch) => void calls.push(`undo ${id} ${epoch}`),
    newRequestId: () => `req-${++ids}`,
  }
  return { model: new ShareModel(deps, 'user_ben', ['designer']), calls, sent }
}

test('Share sends the ticked agents at the level, with a request id', async () => {
  const { model, sent } = rig(() => null)
  model.toggle('coder')
  model.setLevel('work')
  await model.share()
  assert.deepEqual(sent, [{ userId: 'user_ben', agents: [{ agent: 'designer', level: 'work' }, { agent: 'coder', level: 'work' }], requestId: 'req-1' }])
  assert.equal(model.phase.kind, 'shared')
})

test('the level starts at Can ask', async () => {
  const { model, sent } = rig(() => null)
  await model.share()
  assert.equal(sent[0]?.agents[0]?.level, 'ask')
})

test('a double click is one share; a retry after a failure reuses the request id; a change makes a new one', async () => {
  const { model, sent } = rig((n) => (n === 1 ? new Error('offline') : null))
  const both = Promise.all([model.share(), model.share()])
  await both
  assert.equal(sent.length, 1, 'the second press did nothing')
  assert.equal(model.phase.kind, 'failed')
  await model.share()
  assert.deepEqual(sent.map((s) => s.requestId), ['req-1', 'req-1'])
  model.setLevel('work')
  await model.share()
  assert.equal(sent[2]?.requestId, 'req-2', 'a different share is a different request')
})

test('the host refusing a removed person keeps the popover open and is not an error line', async () => {
  const { model } = rig(() => refusal)
  await model.share()
  assert.deepEqual(model.phase, { kind: 'removed', canAddBack: true, working: false })
})

test('Add back with an ended contact the owner may undo: undo in the cloud, then the same share again', async () => {
  const { model, calls, sent } = rig((n) => (n === 1 ? refusal : null))
  await model.share()
  await model.addBack()
  assert.deepEqual(calls, ['undo ct_1 3'])
  assert.deepEqual(sent.map((s) => s.requestId), ['req-1', 'req-1'])
  assert.equal(model.phase.kind, 'shared')
})

test('Add back with a contact that is live: the host lifts the removal, then the same share again', async () => {
  const { model, calls, sent } = rig((n) => (n === 1 ? refusal : null), [ended({ live: true })])
  await model.share()
  await model.addBack()
  assert.deepEqual(calls, ['unrevoke user_ben'])
  assert.equal(sent.length, 2)
  assert.equal(model.phase.kind, 'shared')
})

test('a second refusal after Add back does not loop: one undo, one more share, then the button waits for the person', async () => {
  const { model, calls, sent } = rig(() => refusal)
  await model.share()
  await model.addBack()
  assert.deepEqual(calls, ['undo ct_1 3'])
  assert.equal(sent.length, 2)
  assert.deepEqual(model.phase, { kind: 'removed', canAddBack: true, working: false })
})

test('an ended contact the owner may not undo (the other side ended it) offers no way back', async () => {
  const { model, calls, sent } = rig(() => refusal, [ended({ mayUndo: false })])
  await model.share()
  await model.addBack()
  assert.deepEqual(calls, [])
  assert.equal(sent.length, 1)
  assert.deepEqual(model.phase, { kind: 'removed', canAddBack: false, working: false })
})

test('with nothing ticked, Share sends nothing', async () => {
  const { model, sent } = rig(() => null)
  model.toggle('designer')
  await model.share()
  assert.equal(sent.length, 0)
})

function accountsRig(setGuestAccounts: ShareDeps['setGuestAccounts']) {
  const deps: ShareDeps = { shareAgent: async () => ({ personId: 'ben', card: 'sc_x', sent: true }), unrevokePerson: async () => {}, contacts: async () => [], undoEnd: async () => {}, setGuestAccounts }
  return new ShareModel(deps, 'user_ben', ['designer', 'coder'])
}

test('the accounts switch starts off, and a share without it makes no accounts call', async () => {
  const calls: string[] = []
  const model = accountsRig(async (a, p, on) => void calls.push(`${a} ${p} ${on}`))
  assert.equal(model.ownAccounts, false)
  await model.share()
  assert.deepEqual(calls, [])
  assert.equal(model.phase.kind, 'shared')
})

test('with the switch on, it is set for each shared agent for the person the host named, after the share', async () => {
  const calls: string[] = []
  const model = accountsRig(async (a, p, on) => void calls.push(`${a} ${p} ${on}`))
  model.setOwnAccounts(true)
  await model.share()
  assert.deepEqual(calls, ['designer ben true', 'coder ben true'])
  assert.equal(model.phase.kind === 'shared' && model.phase.accountsFailed, undefined)
})

test('a switch that fails after the share says so; the share stands', async () => {
  const model = accountsRig(async () => { throw new Error('no') })
  model.setOwnAccounts(true)
  await model.share()
  assert.equal(model.phase.kind === 'shared' && model.phase.accountsFailed, true)
})

test('a host or screen without the switch has no row to show', () => {
  assert.equal(accountsRig(undefined).canOwnAccounts, false)
})

test('a contact I was added by (invitee) shares and undoes exactly like one I added: the role grants nothing', async () => {
  const { model, calls, sent } = rig((n) => (n === 1 ? refusal : null), [ended({ role: 'invitee' })])
  await model.share()
  await model.addBack()
  assert.deepEqual(calls, ['undo ct_1 3'])
  assert.equal(sent.length, 2)
  assert.equal(model.phase.kind, 'shared')
})

type Switches = { routines?: Error; accounts?: Error }
function switchRig(fail: Switches, after: { on: boolean } = { on: false }) {
  const calls: string[] = []
  let shares = 0
  const deps: ShareDeps = {
    shareAgent: async () => (shares++, { personId: 'ben', card: 'sc_x', sent: true }),
    unrevokePerson: async () => {}, contacts: async () => [], undoEnd: async () => {},
    setGuestRoutines: async (a, p, on) => { calls.push(`routines ${a} ${p} ${on}`); if (fail.routines) throw fail.routines },
    guestRoutines: async () => ({ shares: [{ agent: 'designer', person: 'ben', on: after.on }] }),
    setGuestAccounts: async (a, p, on) => { calls.push(`accounts ${a} ${p} ${on}`); if (fail.accounts) throw fail.accounts },
  }
  const model = new ShareModel(deps, 'user_ben', ['designer'])
  model.setRoutines(true)
  model.setOwnAccounts(true)
  return { model, calls, shares: () => shares }
}
const failedOf = (m: ShareModel) => m.phase.kind === 'shared' ? [!!m.phase.routinesFailed, !!m.phase.accountsFailed] : null
const no = () => Object.assign(new Error('no'), { status: 400 })

test('both switches are set after the share', async () => {
  const { model, calls } = switchRig({})
  await model.share()
  assert.deepEqual(calls, ['routines designer ben true', 'accounts designer ben true'])
  assert.deepEqual(failedOf(model), [false, false])
  assert.equal(model.routines, true)
})

test('one failing switch does not stop the other, and the failed one goes back to off', async () => {
  for (const [fail, want] of [[{ routines: no() }, [true, false]], [{ accounts: no() }, [false, true]], [{ routines: no(), accounts: no() }, [true, true]]] as const) {
    const { model, calls } = switchRig(fail)
    await model.share()
    assert.equal(calls.length, 2)
    assert.deepEqual(failedOf(model), want)
    assert.equal(model.routines, !want[0])
    assert.equal(model.ownAccounts, !want[1])
  }
})

test('a routines set with no reply that did take is not a failure', async () => {
  const { model } = switchRig({ routines: Object.assign(new Error('timeout'), { status: 0 }) }, { on: true })
  await model.share()
  assert.deepEqual(failedOf(model), [false, false])
})

test('trying the accounts switch again after it failed sets only the switch', async () => {
  const fail: Switches = { accounts: no() }
  const { model, calls, shares } = switchRig(fail)
  await model.share()
  delete fail.accounts
  calls.length = 0
  model.setOwnAccounts(true)
  await new Promise((r) => setImmediate(r))
  assert.deepEqual(calls, ['accounts designer ben true'])
  assert.equal(shares(), 1)
  assert.deepEqual(failedOf(model), [false, false])
})

test('routines turned on from the row after a failure drops the line about it', async () => {
  const { model } = switchRig({ routines: no() })
  await model.share()
  model.routinesTook()
  assert.deepEqual(failedOf(model), [false, false])
})
