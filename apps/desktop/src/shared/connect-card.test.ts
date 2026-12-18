import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from './models.ts'
import { connectButton, connectCaption, connectFailure, connectOf, connectPhase, connectTitle, filledFields, IDLE, isConnectCard } from './connect-card.ts'
import { decisionQuestion } from './asks.ts'

const connect = { service: 'composio-googlecalendar', title: 'Google Calendar', logo: null, kind: 'composio', plan: 'signin', agent: 'Personal', why: 'To read your week.', account: null, state: 'pending' }
const entry = (data: Record<string, unknown> = {}, over: Record<string, unknown> = {}) => ({ kind: 'permission', data: { card: 'connect', status: 'pending', connect, ...data }, ...over }) as unknown as Entry

test('a connect card needs data.card and a readable data.connect on a permission entry', () => {
  assert.equal(isConnectCard(entry()), true)
  assert.equal(isConnectCard(entry({ connect: undefined })), false)
  assert.equal(isConnectCard(entry({ connect: { service: 'x' } })), false)
  assert.equal(isConnectCard(entry({ card: 'key' })), false)
  assert.equal(isConnectCard(entry({}, { kind: 'message' })), false)
})

test('parse: an unknown plan reads as the sign-in, an unknown kind as composio', () => {
  const c = connectOf(entry({ connect: { ...connect, plan: 'later', kind: 'odd', account: 'kai@example.com', logo: 'https://x/y.png' } }))!
  assert.equal(c.plan, 'signin')
  assert.equal(c.kind, 'composio')
  assert.equal(c.account, 'kai@example.com')
  assert.equal(c.logo, 'https://x/y.png')
})

test('phase: the host settles first, then what this device is doing', () => {
  assert.equal(connectPhase(entry(), IDLE), 'waiting')
  assert.equal(connectPhase(entry(), { ...IDLE, connecting: true }), 'connecting')
  assert.equal(connectPhase(entry(), { ...IDLE, fields: true }), 'fields')
  assert.equal(connectPhase(entry(), { ...IDLE, failed: 'general' }), 'failed')
  // Another device connected it: this one shows the row, whatever it was doing.
  assert.equal(connectPhase(entry({ connect: { ...connect, state: 'connected' } }), { ...IDLE, connecting: true }), 'connected')
  for (const state of ['denied', 'expired', 'voided']) assert.equal(connectPhase(entry({ connect: { ...connect, state } }), IDLE), 'declined', state)
  assert.equal(connectPhase(entry({ status: 'answered', selected: 'connect' }), IDLE), 'connected')
  assert.equal(connectPhase(entry({ status: 'answered', selected: 'deny' }), IDLE), 'declined')
})

test('words: title, button and caption follow the plan', () => {
  const signin = connectOf(entry())!
  const grant = connectOf(entry({ connect: { ...connect, plan: 'grant', account: 'kai@example.com' } }))!
  assert.equal(connectTitle(signin, 'Personal'), 'Connect Google Calendar')
  assert.equal(connectTitle(grant, 'Personal'), 'Give Personal access to Google Calendar')
  assert.equal(connectButton(signin, 'waiting'), 'Connect')
  assert.equal(connectButton(grant, 'waiting'), 'Give access')
  assert.equal(connectButton(grant, 'failed'), 'Try again')
  assert.equal(connectCaption(signin, 'Personal'), 'Only Personal gets this connection.')
  assert.equal(connectCaption(grant, 'Personal'), 'Only Personal gets this connection. Account: kai@example.com')
})

test('failure: the offline line names the computer when it is known', () => {
  const c = connectOf(entry())!
  assert.equal(connectFailure(c, 'general', 'Studio'), "Couldn't connect Google Calendar. Nothing changed.")
  assert.equal(connectFailure(c, 'offline', 'Studio'), "Studio is offline. Try again when it's back.")
  assert.equal(connectFailure(c, 'offline', null), "The computer is offline. Try again when it's back.")
})

test('fields: only the filled ones are sent', () => {
  assert.deepEqual(filledFields({ a: 'x', b: '' }), { a: 'x' })
})

test('the Feed row says what the card wants', () => {
  assert.equal(decisionQuestion(entry()), 'Wants you to connect Google Calendar')
})
