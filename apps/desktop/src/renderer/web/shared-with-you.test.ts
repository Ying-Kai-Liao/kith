import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { MyAccounts } from '../../shared/host-contract.gen.ts'
import { accountAction, accountLine, accountsView, askOwnerDraft, connectLines, levelLabel, ownerChat, mockSharedWithYou, sharedAgentRows, useWithRows, usedByLine } from './shared-with-you.ts'

test('role maps to the two levels, unknown to none', () => {
  assert.equal(levelLabel('guest'), 'Can ask')
  assert.equal(levelLabel('member'), 'Can work')
  assert.equal(levelLabel(undefined), null)
})

test('rows put Can work first, then by name; no role gives names only', () => {
  const rows = sharedAgentRows([
    { agent: 'b', name: 'Beta', role: 'guest' },
    { agent: 'z', name: null, role: 'member' },
    { agent: 'a', name: 'Alpha', role: 'guest' },
  ])
  assert.deepEqual(rows.map((r) => [r.name, r.level]), [['z', 'Can work'], ['Alpha', 'Can ask'], ['Beta', 'Can ask']])
  assert.equal(sharedAgentRows([{ agent: 'x', name: 'X' }])[0].level, null)
  assert.deepEqual(sharedAgentRows([]), [])
})

test('the mock provider shows no rooms', () => assert.deepEqual(mockSharedWithYou.rooms('c'), []))

const acct = (over: Partial<MyAccounts['accounts'][number]> = {}): MyAccounts['accounts'][number] => ({ connector: 'composio-googledrive', name: 'Google Drive', state: 'connected', email: 'ben@example.com', usedBy: ['designer'], ...over })

test('Your accounts stays hidden until the owner allows it on a share', () => {
  assert.equal(accountsView(null).visible, false)
  assert.equal(accountsView({ accounts: [], agents: [] }).visible, false)
  assert.equal(accountsView({ accounts: [], agents: [{ agent: 'designer', allowed: false }] }).visible, false)
  assert.equal(accountsView({ accounts: [], agents: [{ agent: 'designer', allowed: true }] }).visible, true)
})

test('an allowed share with no account shows Not connected with Connect', () => {
  const [row] = accountsView({ accounts: [], agents: [{ agent: 'designer', allowed: true }] }).rows
  assert.equal(row!.state, 'notConnected')
  assert.equal(accountLine(row!, 'Kai'), 'Not connected')
  assert.equal(accountAction(row!.state), 'Connect')
})

test('every host state maps to its row: connecting, connected with the email, signed out, failed', () => {
  const agents = [{ agent: 'designer', allowed: true }]
  const of = (state: MyAccounts['accounts'][number]['state']) => accountsView({ accounts: [acct({ state })], agents }).rows[0]!
  assert.equal(accountLine(of('connecting'), 'Kai'), 'Waiting for Google…')
  assert.equal(accountLine(of('connected'), 'Kai'), 'ben@example.com · read only')
  assert.equal(accountLine(of('signedOut'), 'Kai'), 'Signed out at Google')
  assert.equal(accountAction(of('signedOut').state), 'Sign in')
  assert.equal(of('failed').state, 'failed')
  assert.equal(accountAction('failed'), 'Try again')
})

test('Kai turning the switch off shows "Kai turned this off" with Ask Kai, whatever Google says', () => {
  const view = accountsView({ accounts: [acct()], agents: [{ agent: 'designer', allowed: false }] })
  assert.equal(view.visible, true)
  assert.equal(view.rows[0]!.state, 'off')
  assert.equal(accountLine(view.rows[0]!, 'Kai'), 'Kai turned this off')
  assert.equal(accountAction('off'), 'Ask')
})

test('Use with: a switch where Kai allows it, a line with no control where not; mixed switches', () => {
  const data: MyAccounts = { accounts: [acct({ usedBy: ['designer'] })], agents: [{ agent: 'designer', allowed: true }, { agent: 'coder', allowed: true }, { agent: 'pacer', allowed: false }] }
  const row = accountsView(data).rows[0]!
  const uses = useWithRows(data, row, (a) => a.toUpperCase())
  assert.deepEqual(uses.map((u) => [u.name, u.allowed, u.on]), [['DESIGNER', true, true], ['CODER', true, false], ['PACER', false, false]])
})

test('the copy names the owner, computer and agent', () => {
  const lines = connectLines(['designer'], 'Google Drive', 'Kai', 'Studio Mac')
  assert.equal(lines.title, 'Let designer read your Google Drive')
  assert.equal(lines.kept.body, "What designer reads is saved on Studio Mac. The sign-in sits in Kai's Composio account, so Kai could open your Drive too.")
  assert.equal(usedByLine([]), 'Used by no agent')
  assert.equal(usedByLine(['designer', 'coder']), 'Used by designer and coder')
  assert.equal(askOwnerDraft('designer', 'Google Drive'), 'Could designer use my Google Drive again?')
})

test('Ask Kai finds the owner chat by computer or user id, never by name', () => {
  const c = (id: string, name: string, computer?: string, live = true) => ({ id, live, other: { userId: id, name }, directory: computer ? { computers: [{ computerId: computer }] } : null })
  const contacts = [c('a', 'Kai'), c('b', 'K', 'mac-1')]
  assert.equal(ownerChat(contacts, { computerId: 'mac-1' })?.id, 'b')
  assert.equal(ownerChat(contacts, { computerId: 'mac-9' }), null)
  assert.equal(ownerChat(contacts, { computerId: 'mac-9', userId: 'a' })?.id, 'a')
  assert.equal(ownerChat([c('b', 'K', 'mac-1', false)], { computerId: 'mac-1' }), null)
  assert.equal(ownerChat([c('b', 'K', 'mac-1'), c('d', 'D', 'mac-1')], { computerId: 'mac-1' }), null)
})

test("the connect copy follows the switches: one agent is named, two or more read as the owner's agents", () => {
  const many = connectLines(['designer', 'coder'], 'Google Drive', 'Kai', 'Studio Mac')
  assert.equal(many.title, "Let Kai's agents read your Google Drive")
  assert.equal(many.read.body, "They can find and read files. They can't change, share or delete them.")
  assert.equal(many.kept.body, "What they read is saved on Studio Mac. The sign-in sits in Kai's Composio account, so Kai could open your Drive too.")
  assert.equal(connectLines(['designer'], 'Google Drive', 'Kai', 'Studio Mac').read.body, "designer can find and read files. It can't change, share or delete them.")
})
