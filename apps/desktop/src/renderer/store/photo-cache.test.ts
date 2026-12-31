import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { test } from 'node:test'
import { PHOTO_MAX_BYTES, PhotoCache, photoBytes, sniffPhoto, type PhotoDisk } from './photo-cache.ts'

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3])
const hashOf = (b: Uint8Array) => createHash('sha256').update(b).digest('hex')
const sent = (b: Uint8Array) => ({ data: Buffer.from(b).toString('base64url') })
const settle = () => new Promise((r) => setTimeout(r, 0))

function rig(kept = new Map<string, Uint8Array>()) {
  const revoked: string[] = []
  let made = 0
  const disk: PhotoDisk = {
    get: async (h) => kept.get(h) ?? null,
    put: async (h, b) => void kept.set(h, b),
    hashes: async () => [...kept.keys()],
    remove: async (h) => void kept.delete(h),
  }
  const cache = new PhotoCache({ disk, createURL: () => `blob:${++made}`, revokeURL: (u) => revoked.push(u), digest: async (b) => hashOf(b) })
  return { cache, kept, revoked }
}

test('one request per hash however many faces ask, and the bytes are kept', async () => {
  const { cache, kept } = rig()
  let asked = 0
  const load = async () => (asked++, sent(PNG))
  const hash = hashOf(PNG)
  assert.equal(cache.url(hash, load), null)
  cache.url(hash, load)
  await settle()
  await settle()
  assert.equal(cache.url(hash, load), 'blob:1')
  assert.equal(asked, 1)
  assert.deepEqual(kept.get(hash), PNG)
})

test('shown from disk while offline; offline with nothing is not a failure', async () => {
  const { cache } = rig(new Map([[hashOf(PNG), PNG]]))
  cache.url(hashOf(PNG), null)
  cache.url('missing', null)
  await settle()
  await settle()
  assert.equal(cache.url(hashOf(PNG), null), 'blob:1')
  let asked = 0
  cache.url('missing', async () => (asked++, sent(PNG)))
  await settle()
  await settle()
  assert.equal(asked, 1)
})

test('wrong type, wrong hash, too big and a refusal show nothing and are not asked again until a retry', async () => {
  const html = new TextEncoder().encode('<svg/>')
  const big = new Uint8Array(PHOTO_MAX_BYTES + 1)
  big.set(PNG)
  for (const [hash, answer] of [[hashOf(html), () => sent(html)], ['other', () => sent(PNG)], [hashOf(big), () => sent(big)], ['refused', null]] as const) {
    const { cache, kept } = rig()
    let asked = 0
    const load = async () => {
      asked++
      if (!answer) throw new Error('refused')
      return answer()
    }
    cache.url(hash, load)
    await settle()
    await settle()
    assert.equal(cache.url(hash, load), null)
    assert.equal(asked, 1)
    assert.equal(kept.size, 0)
    cache.retry()
    cache.url(hash, load)
    await settle()
    assert.equal(asked, 2)
  }
})

test('a hash no member list names is deleted and its URL released; release keeps the disk', async () => {
  const { cache, kept, revoked } = rig()
  const hash = hashOf(PNG)
  cache.url(hash, async () => sent(PNG))
  await settle()
  await settle()
  await cache.keep(new Set([hash]))
  assert.equal(kept.size, 1)
  cache.release()
  assert.deepEqual(revoked, ['blob:1'])
  assert.equal(kept.size, 1)
  await cache.keep(new Set())
  assert.equal(kept.size, 0)
})

test('an answer that arrives after its hash was dropped is thrown away', async () => {
  const { cache, kept } = rig()
  let answer!: (v: { data: string }) => void
  cache.url(hashOf(PNG), () => new Promise((r) => (answer = r)))
  await settle()
  await cache.keep(new Set())
  answer(sent(PNG))
  await settle()
  await settle()
  assert.equal(kept.size, 0)
})

test('the bytes decide the type', () => {
  assert.equal(sniffPhoto(new Uint8Array([0xff, 0xd8, 0xff, 0xe0])), 'image/jpeg')
  assert.equal(sniffPhoto(new TextEncoder().encode('RIFF0000WEBPxx')), 'image/webp')
  assert.equal(sniffPhoto(new TextEncoder().encode('GIF89a')), null)
  assert.equal(photoBytes('a'.repeat(PHOTO_MAX_BYTES * 2)), null)
  assert.equal(photoBytes(undefined), null)
})
