import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { memberPreview, shortSender } from './room-preview.ts'

const room = {
  ownerName: 'Rowan Pike',
  members: [{ name: 'Ines Duarte', key: 'k-ines', owner: false, you: false }],
  agentList: [{ id: 'a1', name: 'designer' }],
}
const entry = (kind: 'user' | 'agent' | 'notice', data: Record<string, unknown>) => ({ kind, data }) as unknown as Entry

test('another person is named by first name, the viewer is "You", an agent by its name', () => {
  assert.equal(memberPreview([entry('user', { text: 'Hi', sender: { person: 'k-ines', name: 'Old' } })], room), 'Ines: Hi')
  assert.equal(memberPreview([entry('user', { text: 'Hi', clientNonce: 'n' })], room), 'You: Hi')
  assert.equal(memberPreview([entry('user', { text: 'Hi' })], room), 'Rowan: Hi')
  assert.equal(memberPreview([entry('agent', { text: 'Done', final: true, author: 'a1' })], room), 'designer: Done')
})

test('join lines and narration are not the last thing said', () => {
  const said = entry('user', { text: 'Hi', sender: { person: 'k-ines' } })
  assert.equal(memberPreview([said, entry('agent', { text: 'thinking', final: false }), entry('notice', { text: 'Sam joined' })], room), 'Ines: Hi')
  assert.equal(memberPreview([entry('notice', { text: 'Sam joined' })], room), null)
})

test('an unsent message, a file with no words, and a nameless sender', () => {
  assert.equal(memberPreview([entry('user', { status: 'unsent', sender: { person: 'k-ines' } })], room), 'Ines: Message unsent')
  assert.equal(memberPreview([entry('user', { attachments: [{ name: 'menu.pdf' }], sender: { person: 'k-ines' } })], room), 'Ines: menu.pdf')
  assert.equal(memberPreview([entry('user', { text: 'Hi', sender: { person: 'k-new' } })], room), 'A guest: Hi')
})

test("the owner's preview shortens a person's full name and nothing else", () => {
  assert.equal(shortSender('Ines Duarte: see you', ['Ines Duarte']), 'Ines: see you')
  assert.equal(shortSender('designer: Ines Duarte: said', ['Ines Duarte']), 'designer: Ines Duarte: said')
  assert.equal(shortSender('A guest: hi', ['A guest']), 'A guest: hi')
})
