import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { InviteLink } from '../../shared/invite.ts'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

const stored = new Map<string, string>()
/** What the next re-read of the account finds; null is a read that failed. */
let fresh: { name: string | null } | null = null
/** What saving the name answers: null is saved. */
let nameFailure: string | null = null
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => stored.get(k) ?? null, setItem: (k: string, v: string) => void stored.set(k, v) },
  window: { kith: { relay: {}, cloud: { request: async () => ({}) }, account: { refresh: async () => fresh, setName: async () => nameFailure } } },
})

const { account } = await import('./account')
const { NamePrompt, namePrompt } = await import('./name-gate')
const { appJoinDeps } = await import('./invite-join')

const nameless = (userId: string) => ({ userId, email: null, avatarURL: null, photos: [], name: null, hasImage: false })
const link = { computerId: 'cmp_1', inviteId: 'inv_1' } as InviteLink

test('a skip is remembered across restarts, for that account only', () => {
  new NamePrompt().skip('user-ada')
  const restarted = new NamePrompt()
  assert.equal(restarted.isSkipped('user-ada'), true)
  assert.equal(restarted.isSkipped('user-bo'), false)
})

test('the later dialog opens only when a fresh read of the account still has no name', async () => {
  account.user = nameless('user-ada')
  const prompt = new NamePrompt()
  for (const [read, shown] of [[{ name: null }, 'user-ada'], [{ name: 'Ada' }, null], [null, null]] as const) {
    fresh = read
    await prompt.check('user-ada')
    assert.equal(prompt.nameless, shown)
  }
})

test('a join reads the account again, and asks unless a name is found', async () => {
  account.user = nameless('user-ada')
  for (const [read, asks] of [[{ name: 'Ada' }, false], [{ name: null }, true], [null, true]] as const) {
    fresh = read
    let asked = false
    const join = appJoinDeps(link, async () => {}).ensureName!(() => {
      asked = true
      // Once the dialog waits, back out so the promise settles.
      queueMicrotask(() => namePrompt.cancel())
    })
    if (asks) await assert.rejects(join)
    else await join
    assert.equal(asked, asks)
  }
})

test('a save of the step that said "name and photo" records the account as told, across restarts and for it alone', async () => {
  account.user = nameless('user-cy')
  assert.equal(await new NamePrompt().save('Cy', true), null)
  assert.equal(new NamePrompt().wasToldPhoto('user-cy'), true)
  assert.equal(new NamePrompt().wasToldPhoto('user-di'), false)
})

test('a skip, a step that said only the name, and a failed save tell nobody about the photo', async () => {
  account.user = nameless('user-ed')
  const prompt = new NamePrompt()
  prompt.skip('user-ed')
  await prompt.save('Ed')
  nameFailure = "Couldn't save."
  assert.equal(await prompt.save('Ed', true), "Couldn't save.")
  nameFailure = null
  assert.equal(new NamePrompt().wasToldPhoto('user-ed'), false)
})

test('what another window told is seen by one already open', () => {
  const open = new NamePrompt()
  assert.equal(open.wasToldPhoto('user-fi'), false)
  new NamePrompt().tellPhoto('user-fi')
  assert.equal(open.wasToldPhoto('user-fi'), true)
})

test('a name that arrives another way ends the waiting join, for the account that was asked only', async () => {
  account.user = nameless('user-gu')
  const prompt = new NamePrompt()
  let joined = false
  const join = prompt.ask(link).then(() => void (joined = true))
  prompt.named('user-other')
  assert.equal(prompt.join?.link, link)
  prompt.named('user-gu')
  await join
  assert.equal(prompt.join, null)
  assert.equal(joined, true)
})
