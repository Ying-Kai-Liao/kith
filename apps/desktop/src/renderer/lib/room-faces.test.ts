import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EMPTY_INDEX, memberFace, memberHashes, memberSweep, ownerFace, ownerHashes, type FaceIndex } from './room-faces.ts'

const index: FaceIndex = {
  ownerPhoto: 'own',
  people: [{ personId: 'guest-1', key: 'p_1', photo: 'h1' }, { personId: 'guest-2', key: 'p_2', photo: 'h2' }, { personId: 'old', key: null, photo: null }],
  rooms: { g: ['guest-1'] },
}

test('the owner matches a person id to the people row: seed and request by key, photo only while seated', () => {
  assert.deepEqual(ownerFace(index, 'g', 'guest-1'), { seed: 'p_1', sky: undefined, photo: 'h1', key: 'p_1' })
  assert.deepEqual(ownerFace(index, 'g', 'guest-2'), { seed: 'p_2', sky: undefined, photo: null, key: 'p_2' })
  assert.deepEqual(ownerFace(index, 'g', null), { seed: 'owner', sky: undefined, photo: 'own', key: null })
  assert.deepEqual(ownerFace(index, 'g', 'gone'), { seed: 'gone', sky: undefined, photo: null, key: null })
})

test('an invited person matches by member key; the owner entry has none', () => {
  const room = { members: [{ name: 'Rowan', owner: true, you: false, photo: 'own' }, { name: 'Ines', owner: false, you: true, key: 'p_1', photo: 'h1' }] }
  assert.deepEqual(memberFace(room, null), { seed: 'owner', sky: undefined, photo: 'own', key: null })
  assert.deepEqual(memberFace(room, 'p_1'), { seed: 'p_1', sky: undefined, photo: 'h1', key: 'p_1' })
  assert.deepEqual(memberFace(room, 'p_gone'), { seed: 'p_gone', sky: undefined, photo: null, key: 'p_gone' })
  assert.deepEqual([...memberHashes([room])].sort(), ['h1', 'own'])
})

test('a host from before photos gives drawn faces', () => {
  const old: FaceIndex = { ...EMPTY_INDEX, people: [{ personId: 'guest-1', key: null, photo: null }], rooms: { g: ['guest-1'] } }
  assert.deepEqual(ownerFace(old, 'g', 'guest-1'), { seed: 'guest-1', sky: undefined, photo: null, key: null })
  assert.equal(memberFace({ members: undefined }, 'p_1').photo, null)
  assert.equal(ownerHashes(old).size, 0)
  assert.deepEqual([...ownerHashes(index)].sort(), ['h1', 'h2', 'own'])
})

test('the host sky of a member or row is used; someone who left keeps the one on their message', () => {
  const room = { members: [{ name: 'Ines', owner: false, you: true, key: 'p_1', sky: 5 }] }
  assert.equal(memberFace(room, 'p_1', 3).sky, 5)
  assert.equal(memberFace(room, 'p_gone', 3).sky, 3)
  const kept: FaceIndex = { ...index, ownerSky: 2, people: [{ personId: 'guest-1', key: 'p_1', photo: null, sky: 6 }] }
  assert.equal(ownerFace(kept, 'g', 'guest-1').sky, 6)
  assert.equal(ownerFace(kept, 'g', null).sky, 2)
  assert.equal(ownerFace(kept, 'g', 'gone', 1).sky, 1)
})

test('rooms not read yet sweep nothing; rooms read as none sweep every photo', () => {
  const unread = { myRooms: new Map(), closedRooms: new Set<string>(), myRoomsRead: false }
  assert.equal(memberSweep(unread), null)
  assert.deepEqual(memberSweep({ ...unread, myRoomsRead: true }), new Set())
  assert.deepEqual(memberSweep({ ...unread, closedRooms: new Set(['g']) }), new Set())
})
