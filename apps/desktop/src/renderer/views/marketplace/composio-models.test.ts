import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  accountOf, appState, composioSlug, disconnectMessage, disconnectedButLeft, emptyApps, firstSentence, joinNames, moreApps, removeKeyMessage, subtitleCandidates,
} from './composio-models.ts'

const app = (slug: string) => ({ slug, name: slug })

test('appState: signed out beats connected, active means connected', () => {
  assert.equal(appState({}), 'notConnected')
  assert.equal(appState({ connection: { status: 'initiated' } }), 'notConnected')
  assert.equal(appState({ connection: { status: 'active' } }), 'connected')
  assert.equal(appState({ connection: { status: 'active' }, needsSignIn: true }), 'signedOut')
})

test('firstSentence cuts at the first sentence and never invents text', () => {
  assert.equal(firstSentence('Email from Google. Send, read and label.'), 'Email from Google.')
  assert.equal(firstSentence('No full stop here'), 'No full stop here')
  assert.equal(firstSentence('v1.2 of the thing is great. More.'), 'v1.2 of the thing is great.')
  assert.equal(firstSentence(null), '')
})

test('names read as a list', () => {
  assert.equal(joinNames([]), '')
  assert.equal(joinNames(['scout']), 'scout')
  assert.equal(joinNames(['scout', 'personal']), 'scout and personal')
  assert.equal(joinNames(['a', 'b', 'c']), 'a, b and c')
})

test('the disconnect and remove-key texts name who loses what', () => {
  assert.equal(disconnectMessage('Gmail', ['scout', 'personal']), 'Composio forgets your Gmail sign-in. scout and personal lose it.')
  assert.equal(disconnectMessage('Gmail', ['scout']), 'Composio forgets your Gmail sign-in. scout loses it.')
  assert.equal(disconnectMessage('Gmail', []), 'Composio forgets your Gmail sign-in. No agent uses it now.')
  assert.equal(removeKeyMessage(['scout'], ['Gmail', 'Slack']), 'scout lose Gmail and Slack until you add a key again.')
  assert.equal(removeKeyMessage([], ['Gmail']), 'Agents lose Gmail until you add a key again.')
})

test('the host disconnect sentences: only "Disconnected, but" means the app is already gone', () => {
  assert.equal(disconnectedButLeft('Disconnected, but one agent kept it. Remove it again to finish.'), true)
  assert.equal(disconnectedButLeft("Couldn't disconnect: Composio is down. Nothing changed."), false)
})

test('wire rows: needsSignIn null is fine, the account label is under connection on toolkit rows', () => {
  assert.equal(appState({ connection: { status: 'active' }, needsSignIn: null }), 'connected')
  assert.equal(appState({ connection: { status: 'initiated' }, needsSignIn: true }), 'signedOut')
  assert.equal(accountOf({ connection: { id: 'c', status: 'active', accountLabel: 'kai@example.com' } }), 'kai@example.com')
  assert.equal(accountOf({ accountLabel: 'a@b.c' }), 'a@b.c')
  assert.equal(accountOf({ connection: { id: 'c', status: 'active' } }), null)
  assert.equal(accountOf({}), null)
})

test('composioSlug only reads Composio connector ids', () => {
  assert.equal(composioSlug('composio-gmail'), 'gmail')
  assert.equal(composioSlug('notion'), null)
})

test('paging appends the next page, keeps the cursor and drops repeats', () => {
  let page = moreApps(emptyApps(), [app('gmail'), app('slack')], 'c1')
  assert.equal(page.next, 'c1')
  page = moreApps(page, [app('slack'), app('github')], null)
  assert.deepEqual(page.items.map((a) => a.slug), ['gmail', 'slack', 'github'])
  assert.equal(page.next, null)
})

test('subtitleCandidates: sentence, then a clause of two words or more, else nothing', () => {
  assert.deepEqual(subtitleCandidates('Manage your boards, cards and lists. More.'), ['Manage your boards, cards and lists', 'Manage your boards'])
  assert.deepEqual(subtitleCandidates('Events and invites (and more); free time'), ['Events and invites (and more); free time', 'Events and invites'])
  assert.deepEqual(subtitleCandidates('Plan and track — across teams'), ['Plan and track — across teams', 'Plan and track'])
  // A one-word clause is not a phrase.
  assert.deepEqual(subtitleCandidates('Repos, issues and pull requests.'), ['Repos, issues and pull requests'])
  assert.deepEqual(subtitleCandidates(null), [])
  assert.deepEqual(subtitleCandidates('   '), [])
})

test('subtitleCandidates: "e.g.", "v1.2" and "1,000" do not break a phrase', () => {
  assert.deepEqual(subtitleCandidates('Tools e.g. search and fetch. More.'), ['Tools e.g. search and fetch'])
  assert.deepEqual(subtitleCandidates('v1.2 of the thing is great. More.'), ['v1.2 of the thing is great'])
  assert.deepEqual(subtitleCandidates('Gmail and 1,000 more'), ['Gmail and 1,000 more'])
})
