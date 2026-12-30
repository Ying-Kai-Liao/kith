import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EMPTY_INDEX, memberFace, memberHashes, ownerFace, ownerHashes, type FaceIndex } from './room-faces.ts'

const index: FaceIndex = {
  ownerPhoto: 'own',
  people: [{ personId: 'guest-1', key: 'p_1', photo: 'h1' }, { personId: 'guest-2', key: 'p_2', photo: 'h2' }, { personId: 'old', key: null, photo: null }],
  rooms: { g: ['guest-1'] },
}

test('the owner matches a person id to the people row: seed and request by key, photo only while seated', () => {
  assert.deepEqual(ownerFace(index, 'g', 'guest-1'), { seed: 'p_1', photo: 'h1', key: 'p_1' })
  assert.deepEqual(ownerFace(index, 'g', 'guest-2'), { seed: 'p_2', photo: null, key: 'p_2' })
  assert.deepEqual(ownerFace(index, 'g', null), { seed: 'owner', photo: 'own', key: null })
  assert.deepEqual(ownerFace(index, 'g', 'gone'), { seed: 'gone', photo: null, key: null })
})

test('an invited person matches by member key; the owner entry has none', () => {
  const room = { members: [{ name: 'Rowan', owner: true, you: false, photo: 'own' }, { name: 'Ines', owner: false, you: true, key: 'p_1', photo: 'h1' }] }
  assert.deepEqual(memberFace(room, null), { seed: 'owner', photo: 'own', key: null })
  assert.deepEqual(memberFace(room, 'p_1'), { seed: 'p_1', photo: 'h1', key: 'p_1' })
  assert.deepEqual(memberFace(room, 'p_gone'), { seed: 'p_gone', photo: null, key: 'p_gone' })
  assert.deepEqual([...memberHashes([room])].sort(), ['h1', 'own'])
})

test('a host from before photos gives drawn faces', () => {
  const old: FaceIndex = { ...EMPTY_INDEX, people: [{ personId: 'guest-1', key: null, photo: null }], rooms: { g: ['guest-1'] } }
  assert.deepEqual(ownerFace(old, 'g', 'guest-1'), { seed: 'guest-1', photo: null, key: null })
  assert.equal(memberFace({ members: undefined }, 'p_1').photo, null)
  assert.equal(ownerHashes(old).size, 0)
  assert.deepEqual([...ownerHashes(index)].sort(), ['h1', 'h2', 'own'])
})
