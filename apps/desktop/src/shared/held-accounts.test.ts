import assert from 'node:assert/strict'
import test from 'node:test'
import { currentSession, heldAccounts, reSignInProvider, switchOffered, type HeldSession } from './held-accounts.ts'

const NOW = 1_000_000
const session = (id: string, user: string, status = 'active', extra: Partial<HeldSession> = {}): HeldSession => ({
  id,
  status,
  expire_at: NOW + 1000,
  user: { id: user, email_addresses: [{ id: `e-${user}`, email_address: `${user}@example.com` }], primary_email_address_id: `e-${user}`, external_accounts: [{ provider: 'oauth_google' }] },
  ...extra,
})

test('the current session is the last active one, else the first that works', () => {
  const sessions = [session('s1', 'a'), session('s2', 'b')]
  assert.equal(currentSession(sessions, 's2', NOW)?.id, 's2')
  assert.equal(currentSession(sessions, 'gone', NOW)?.id, 's1')
  assert.equal(currentSession([session('s1', 'a', 'expired')], 's1', NOW), null)
  assert.equal(currentSession([session('s1', 'a', 'active', { expire_at: NOW - 1 })], 's1', NOW), null)
})

test('held accounts list the current one first, with how each signs in', () => {
  const held = heldAccounts([session('s1', 'a'), session('s2', 'b', 'active', { user: { id: 'b', email_addresses: [], external_accounts: [{ provider: 'oauth_apple' }] } })], 's2', NOW)
  assert.deepEqual(held.map((a) => [a.sessionId, a.current, a.signIn, a.email]), [['s2', true, 'Apple', null], ['s1', false, 'Google', 'a@example.com']])
})

test('an expired session stays listed so it can sign in again; ended ones and repeats do not', () => {
  const held = heldAccounts(
    [session('s1', 'a'), session('s2', 'b', 'expired'), session('s3', 'c', 'removed'), session('s4', 'a', 'expired'), session('s5', 'd', 'ended')],
    's1',
    NOW,
  )
  assert.deepEqual(held.map((a) => [a.sessionId, a.expired]), [['s1', false], ['s2', true]])
})

test('only https pictures are kept', () => {
  const [a] = heldAccounts([session('s1', 'a', 'active', { user: { id: 'a', image_url: 'http://x/y.png' } })], 's1', NOW)
  assert.equal(a!.avatarURL, null)
})

test('the switcher shows when signed in and the build takes several, or already holds several', () => {
  const one = heldAccounts([session('s1', 'a')], 's1', NOW)
  const two = heldAccounts([session('s1', 'a'), session('s2', 'b')], 's1', NOW)
  assert.equal(switchOffered(true, true, one), true)
  assert.equal(switchOffered(true, false, one), false)
  assert.equal(switchOffered(true, false, two), true)
  assert.equal(switchOffered(false, true, two), false)
})

test('an account signs in again with the provider it used', () => {
  assert.equal(reSignInProvider({ signIn: 'GitHub' }), 'github')
  assert.equal(reSignInProvider({ signIn: null }), null)
})
