import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { InvitePreviewContent } from '../../shared/invite-preview.ts'
import { invitePlace, roomPlace, seenByLine } from './name-words.ts'

const preview = (extra: object): InvitePreviewContent =>
  ({ v: 1, ownerName: 'Rowan', computerName: 'Desk', expiresAt: 0, items: [{ kind: 'group', name: 'Spring menu', line: '' }], ...extra })

test('a group says photo only where photos work; with no group there is never a photo', () => {
  assert.equal(seenByLine({ owner: 'Rowan', room: 'Spring menu', photos: true }), 'Everyone in Spring menu sees your name and photo.')
  assert.equal(seenByLine({ owner: 'Rowan', room: 'Spring menu', photos: false }), 'Everyone in Spring menu sees your name.')
  assert.equal(seenByLine({ owner: 'Rowan', room: null, photos: false }), 'Rowan sees your name.')
  assert.equal(seenByLine({ owner: null, room: null, photos: false }), 'The people you chat with see your name.')
  assert.equal(invitePlace(preview({ photos: true, items: [{ kind: 'agent', name: 'designer', line: '' }] })).photos, false)
})

test('the invite says whether photos work; no preview, no word and false all mean not', () => {
  assert.equal(invitePlace(preview({ photos: true })).photos, true)
  assert.equal(invitePlace(preview({})).photos, false)
  assert.equal(invitePlace(preview({ photos: false })).photos, false)
  assert.deepEqual(invitePlace(null), { owner: null, room: null, photos: false })
  assert.deepEqual(roomPlace({ name: 'Studio', ownerName: 'Rowan', ...{ photos: true } }), { owner: 'Rowan', room: 'Studio', photos: true })
  assert.deepEqual(roomPlace(undefined), { owner: null, room: null, photos: false })
})
