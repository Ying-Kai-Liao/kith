import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Contact } from '../../shared/cloud-contract.gen.ts'
import { AddPeopleModel, displayName, type AddPeopleDeps } from './add-people.ts'
import { cacheMyCode, cachedMyCode, clearMyCodeCache } from './my-code-cache.ts'

const CODE = 'AbCdEfGhIjKlMnOpQrStUv'
const MINE = 'ZyXwVuTsRqPoNmLkJiHgFe'
const link = (code = CODE) => `https://kithbot.app/p/${code}`

const contact = (over: Partial<Contact> = {}): Contact => ({ contactId: 'ct_1', other: { userId: 'user_ben', name: 'Ben' }, role: 'inviter', epoch: 1, base: 1, live: true, ...over })

function rig(over: Partial<AddPeopleDeps> = {}, signedIn = true) {
  const calls: string[] = []
  const announced: string[] = []
  const deps: AddPeopleDeps = {
    myCode: async () => ({ code: MINE, link: link(MINE) }),
    resetMyCode: async () => ({ code: 'NewCodeNewCodeNewCode12', link: link('NewCodeNewCodeNewCode12') }),
    lookupCode: async (code) => (calls.push(`lookup ${code}`), { userId: 'user_ben', name: 'Ben' }),
    addContact: async (code, via) => (calls.push(`add ${code} ${via}`), contact()),
    contacts: async () => [],
    myUserId: () => 'user_me',
    signedIn: () => signedIn,
    announce: async (c, via) => void announced.push(`${c.contactId} ${via}`),
    ...over,
  }
  return { model: new AddPeopleModel(deps), calls, announced }
}

test('a pasted link looks the code up and asks first: nothing is added until the yes', async () => {
  const { model, calls } = rig()
  await model.paste(link())
  assert.deepEqual(model.phase, { kind: 'confirm', person: { userId: 'user_ben', name: 'Ben' } })
  assert.deepEqual(calls, [`lookup ${CODE}`])
})

test('Add <name> adds with via link, never sends an epoch, lands on the contact and tells the other side once', async () => {
  const bodies: unknown[] = []
  const { model, announced } = rig({ addContact: async (...args) => (bodies.push(args), contact()) })
  await model.paste(`kith://contact?code=${CODE}`)
  await model.confirm()
  await model.confirm()
  assert.deepEqual(model.phase, { kind: 'added', person: { userId: 'user_ben', name: 'Ben' }, contactId: 'ct_1' })
  assert.deepEqual(bodies, [[CODE, 'link']], 'one add, no epoch in what is sent')
  assert.deepEqual(announced, ['ct_1 link'])
})

test('Cancel on the confirm card adds nothing', async () => {
  const { model, calls } = rig()
  await model.paste(link())
  model.dismiss()
  assert.equal(model.phase.kind, 'idle')
  assert.deepEqual(calls, [`lookup ${CODE}`])
})

test('a contact that was already live is the same contact and nobody is told a second time', async () => {
  const { model, announced } = rig({ contacts: async () => [contact()] })
  await model.paste(link())
  await model.confirm()
  assert.equal(model.phase.kind, 'added')
  assert.deepEqual(announced, [])
})

test('a failed announce does not undo the add', async () => {
  const { model } = rig({ announce: async () => { throw new Error('offline') } })
  await model.paste(link())
  await model.confirm()
  assert.equal(model.phase.kind, 'added')
})

test('the error words: not a link, own code, a code that does not work, a failed add', async () => {
  const { model } = rig()
  await model.paste('hello')
  assert.deepEqual(model.phase, { kind: 'line', text: "That isn't a Kith link." })
  await model.paste(link(MINE))
  assert.deepEqual(model.phase, { kind: 'line', text: "That's your own code." })
  await model.paste('https://kithbot.app/p/short')
  assert.deepEqual(model.phase, { kind: 'line', text: "That code doesn't work. Ask for a new one." })

  const own = rig({ lookupCode: async () => ({ userId: 'user_me', name: 'Me' }) })
  await own.model.paste(link())
  assert.deepEqual(own.model.phase, { kind: 'line', text: "That's your own code." })

  const gone = rig({ lookupCode: async () => { throw { status: 404, code: 'notFound', message: null } } })
  await gone.model.paste(link())
  assert.deepEqual(gone.model.phase, { kind: 'line', text: "That code doesn't work. Ask for a new one." })

  const down = rig({ addContact: async () => { throw { status: 0, code: 'unreachable', message: 'x' } } })
  await down.model.paste(link())
  await down.model.confirm()
  assert.equal(down.model.phase.kind, 'line')
})

test('a link pasted while signed out waits for the sign-in and then goes on', async () => {
  let signed = false
  const { model, calls } = rig({ signedIn: () => signed })
  await model.paste(link())
  assert.deepEqual(model.phase, { kind: 'waiting', code: CODE })
  assert.deepEqual(calls, [])
  signed = true
  await model.resume()
  assert.equal(model.phase.kind, 'confirm')
})

test('Reset my code swaps the code, once at a time', async () => {
  let resets = 0
  const { model } = rig({ resetMyCode: async () => (resets++, { code: 'NewCodeNewCodeNewCode12', link: link('NewCodeNewCodeNewCode12') }) })
  await model.loadMine()
  assert.equal(model.mine?.code, MINE)
  await Promise.all([model.reset(), model.reset()])
  assert.equal(resets, 1)
  assert.equal(model.mine?.code, 'NewCodeNewCodeNewCode12')
})

test('My code: a cached code is there at once, the refresh replaces it, and a failed refresh keeps it', async () => {
  clearMyCodeCache()
  cacheMyCode('user_me', { code: 'OldOldOldOldOldOldOld12', link: link('OldOldOldOldOldOldOld12') })
  const { model } = rig()
  assert.equal(model.mine?.code, 'OldOldOldOldOldOldOld12')
  await model.loadMine()
  assert.equal(model.mine?.code, MINE)
  assert.equal(cachedMyCode('user_me')?.code, MINE)
  const failing = rig({ myCode: async () => Promise.reject(new Error('offline')) })
  assert.equal(failing.model.mine?.code, MINE)
  await failing.model.loadMine()
  assert.equal(failing.model.mine?.code, MINE)
  assert.equal(failing.model.mineFailed, false)
})

test('My code: with nothing cached a failed load says so, and reset writes the new code to the cache', async () => {
  clearMyCodeCache()
  const failing = rig({ myCode: async () => Promise.reject(new Error('offline')) })
  await failing.model.loadMine()
  assert.equal(failing.model.mineFailed, true)
  await failing.model.reset()
  assert.equal(cachedMyCode('user_me')?.code, 'NewCodeNewCodeNewCode12')
})

test('My code: another account never starts with this one', async () => {
  clearMyCodeCache()
  cacheMyCode('user_me', { code: MINE, link: link(MINE) })
  assert.equal(rig({ myUserId: () => 'user_other' }).model.mine, null)
  assert.equal(rig({ myUserId: () => null }).model.mine, null)
})

test('signed out does not request a QR code or report a network failure', async () => {
  let requests = 0
  const { model } = rig({ myCode: async () => { requests++; throw new Error('signed out') } }, false)
  await model.loadMine()
  assert.equal(requests, 0)
  assert.equal(model.mineFailed, false)
})

test('a code reset completing after an account switch never replaces the new code', async () => {
  let user = 'first'
  const { model } = rig({ myUserId: () => user })
  const reset = model.reset()
  user = 'second'
  await reset
  assert.equal(model.mine, null)
  assert.equal(cachedMyCode(user), null)
})

test('the card of a person with no name says "No name yet", never "A guest"', () => {
  assert.equal(displayName({ userId: 'u', name: 'Ben' }), 'Ben')
  for (const name of [null, ' ', 'A guest']) assert.equal(displayName({ userId: 'u', name }), 'No name yet', String(name))
})
