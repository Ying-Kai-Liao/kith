import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { GuestRoutine } from '../../shared/host-contract.gen.ts'
import { GuestRoutinesModel, sharedSwitchNote, stoppedLine, stopBody, type GuestRoutinesDeps } from './guest-routines.ts'

const share = (over: Partial<GuestRoutine> = {}): GuestRoutine => ({ agent: 'designer', person: 'ben', on: false, kept: 0, ...over })
const refused = (status: number, message: string) => Object.assign(new Error(message), { status })
const names = { name: 'Ben', computer: 'Studio Mac' }

/** A host whose reads and sets can be made to fail; `row` is what it holds. */
function rig(row: GuestRoutine | null = share()) {
  const host = { row, readError: null as Error | null, setError: null as Error | null, sets: [] as string[], reads: 0 }
  const deps: GuestRoutinesDeps = {
    guestRoutines: async () => {
      host.reads++
      if (host.readError) throw host.readError
      return { shares: host.row ? [{ ...host.row }] : [] }
    },
    setGuestRoutines: async (agent, person, on) => {
      host.sets.push(`${agent} ${person} ${on}`)
      if (host.setError) throw host.setError
      host.row = { ...host.row!, on }
      return { ...host.row }
    },
  }
  return { host, model: new GuestRoutinesModel(deps) }
}

test('nothing is known before the host answers, then the live value', async () => {
  const { model } = rig(share({ on: true }))
  assert.equal(model.supported, null)
  assert.equal(model.get('designer', 'ben'), null)
  await model.load('designer')
  assert.equal(model.supported, true)
  assert.equal(model.get('designer', 'ben')?.on, true)
})

test('any failure of the first read means no switch; only an unknown method means no routines', async () => {
  const old = rig()
  old.host.readError = refused(404, 'unknown method guestRoutines')
  await old.model.load('designer')
  assert.equal(old.model.supported, false)
  assert.equal(await old.model.beforeStop('designer', 'designer', 'ben', 'Ben'), null)

  const away = rig()
  away.host.readError = refused(0, "Can't reach your computer.")
  await away.model.load('designer')
  assert.equal(away.model.supported, null)
  assert.equal(away.model.get('designer', 'ben'), null)
  assert.equal(await away.model.beforeStop('designer', 'designer', 'ben', 'Ben'), "Any routines Ben has with designer end for good. Sharing again doesn't bring them back.")
})

test('a later read that fails keeps what the host last said', async () => {
  const { host, model } = rig(share({ on: true }))
  await model.load('designer')
  host.readError = refused(0, 'gone')
  await model.load('designer')
  assert.equal(model.get('designer', 'ben')?.on, true)
})

test('a set shows what the host said, and two fast taps send one change', async () => {
  const { host, model } = rig()
  await model.load('designer')
  const first = model.set('designer', 'ben', true, names)
  assert.equal(model.changing('designer', 'ben'), true)
  assert.equal(model.get('designer', 'ben')?.on, false, 'still what the host last said')
  assert.equal(await model.set('designer', 'ben', true, names), false)
  assert.equal(await first, true)
  assert.deepEqual(host.sets, ['designer ben true'])
  assert.equal(model.get('designer', 'ben')?.on, true)
  assert.equal(model.changing('designer', 'ben'), false)
})

test("a refused set shows the host's reason, on this share only", async () => {
  const { host, model } = rig()
  await model.load('designer')
  host.setError = refused(400, "Couldn't change the setting.")
  assert.equal(await model.set('designer', 'ben', true, names), false)
  assert.equal(model.failure('designer', 'ben'), "Couldn't change the setting.")
  assert.equal(model.failure('designer', 'jasmine'), null)
  assert.equal(model.get('designer', 'ben')?.on, false)
})

test('no reply: read again, and say nothing when the change took', async () => {
  const { host, model } = rig()
  await model.load('designer')
  host.setError = refused(0, 'timeout')
  host.row = share({ on: true })
  assert.equal(await model.set('designer', 'ben', true, names), true)
  assert.equal(model.failure('designer', 'ben'), null)
  assert.equal(model.get('designer', 'ben')?.on, true)
})

test('no reply and the change did not take: the failed words, on and off', async () => {
  const on = rig()
  await on.model.load('designer')
  on.host.setError = refused(0, 'timeout')
  await on.model.set('designer', 'ben', true, names)
  assert.equal(on.model.failure('designer', 'ben'), "Couldn't turn this on. Try again.")
  const off = rig(share({ on: true }))
  await off.model.load('designer')
  off.host.setError = refused(0, 'timeout')
  await off.model.set('designer', 'ben', false, names)
  assert.equal(off.model.failure('designer', 'ben'), "Couldn't turn this off. Ben's routines are still on. Try again.")
})

test('no reply and the read fails too: the computer could not be reached', async () => {
  const { host, model } = rig()
  await model.load('designer')
  host.setError = refused(0, 'timeout')
  host.readError = refused(0, 'timeout')
  await model.set('designer', 'ben', true, names)
  assert.equal(model.failure('designer', 'ben'), "Couldn't reach Studio Mac. This may not have changed.")
})

test('a read that started before a set does not undo it', async () => {
  let answer: (v: { shares: GuestRoutine[] }) => void = () => {}
  let held = false
  const model = new GuestRoutinesModel({
    guestRoutines: () => (held ? new Promise((r) => (answer = r)) : Promise.resolve({ shares: [share()] })),
    setGuestRoutines: async () => share({ on: true }),
  })
  await model.load('designer')
  held = true
  const stale = model.load('designer')
  await model.set('designer', 'ben', true, names)
  answer({ shares: [share()] })
  await stale
  assert.equal(model.get('designer', 'ben')?.on, true)
})

test('Stop sharing reads again, asks by the count, and a second press asks nothing more', async () => {
  const { host, model } = rig(share({ kept: 0 }))
  await model.load('designer')
  assert.equal(await model.beforeStop('designer', 'designer', 'ben', 'Ben'), null)
  host.row = share({ kept: 2 })
  const first = model.beforeStop('designer', 'designer', 'ben', 'Ben')
  assert.equal(await model.beforeStop('designer', 'designer', 'ben', 'Ben'), undefined)
  assert.equal(await first, "Ben's 2 routines with designer end for good. Sharing again doesn't bring them back.")
})

test('the words for one, many, none and unknown', () => {
  assert.equal(stopBody('designer', 'Ben', 0), null)
  assert.equal(stopBody('designer', 'Ben', 1), "Ben's routine with designer ends for good. Sharing again doesn't bring it back.")
  assert.equal(stopBody('designer', 'Wes', 3), "Wes' 3 routines with designer end for good. Sharing again doesn't bring them back.")
  assert.equal(stopBody('designer', 'Ben', undefined), "Any routines Ben has with designer end for good. Sharing again doesn't bring them back.")
  assert.equal(stoppedLine('Ben', share({ kept: 2 })), "Ben's 2 routines are stopped. They go on when you turn this on.")
  assert.equal(stoppedLine('Wes', share({ kept: 1 })), "Wes' routine is stopped. It goes on when you turn this on.")
  assert.equal(stoppedLine('Ben', share({ kept: 0 })), null)
  assert.equal(stoppedLine('Ben', share({ kept: undefined })), null)
  assert.equal(stoppedLine('Ben', share({ on: true, kept: 2 })), null)
})

test('shared, but a switch did not take', () => {
  assert.equal(sharedSwitchNote('Ben', false, false), null)
  assert.equal(sharedSwitchNote('Ben', true, false), "Couldn't turn on routines. Try again from Ben's page.")
  assert.equal(sharedSwitchNote('Ben', false, true), "Couldn't turn on Ben's accounts. Try again from Ben's page.")
  assert.equal(sharedSwitchNote('Wes', true, true), "Couldn't turn on routines or Wes' accounts.")
})

test('a person with no name is "This person" where the sentence starts with them', () => {
  assert.equal(stopBody('designer', 'this person', 2), "This person's 2 routines with designer end for good. Sharing again doesn't bring them back.")
  assert.equal(stoppedLine('this person', share({ kept: 1 })), "This person's routine is stopped. It goes on when you turn this on.")
})
