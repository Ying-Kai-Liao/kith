import assert from 'node:assert/strict'
import { test } from 'node:test'
import { faceLetter, fnv1aUtf8, skyOf } from './person-face.ts'
import { SKY_PRESETS } from './logic.ts'

// The same values as the iPhone's tests: both apps must pick the same sky.
test('the sky is FNV-1a over the UTF-8 of the key, modulo 8', () => {
  for (const [seed, hash, sky] of [
    ['owner', 4117187796, 4],
    ['p_0000000000000001', 1521589411, 3],
    ['p_0123456789abcdef', 1045839060, 4],
    ['user_ines', 2474359704, 0],
    ['林', 1589864022, 6],
  ] as const) {
    assert.equal(fnv1aUtf8(seed), hash)
    assert.equal(skyOf(seed), SKY_PRESETS[sky])
  }
})

test('a placeholder name has no letter; a Chinese name has its first character', () => {
  assert.equal(faceLetter('林書瑜'), '林')
  assert.equal(faceLetter('ines'), 'I')
  for (const name of [null, 'A guest', 'The owner', 'No name yet', 'Deleted account']) assert.equal(faceLetter(name), null)
})

test("the host's number picks the sky; absent or out of range, the key does", () => {
  assert.equal(skyOf('owner', 2), SKY_PRESETS[2])
  assert.equal(skyOf('owner', 0), SKY_PRESETS[0])
  for (const bad of [null, undefined, 8, -1, 1.5]) assert.equal(skyOf('owner', bad), SKY_PRESETS[4])
})

// The host computes the number from the account id the same way, so a face seeded by the id matches it.
test('account ids pick these skies', () => {
  for (const [id, sky] of [['user_owner', 2], ['user_ines', 0], ['user_sam', 6], ['user_ann', 6], ['user_callum', 1]] as const) assert.equal(fnv1aUtf8(id) % 8, sky)
})
