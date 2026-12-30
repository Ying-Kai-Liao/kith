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
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => stored.get(k) ?? null, setItem: (k: string, v: string) => void stored.set(k, v) },
  window: { kith: { relay: {}, account: { refresh: async () => fresh } } },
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
