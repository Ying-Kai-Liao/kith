import assert from 'node:assert/strict'
import { test } from 'node:test'
import { claim, clearKeepingTold, noticeIndex, PHOTO_TOLD, photoHere, type PhotoFacts } from './photo-notice.ts'

const room = (photo?: string) => ({ members: [{ name: 'Rowan', owner: true, you: false, photo: 'o' }, { name: 'Ines', owner: false, you: true, photo }] })
const invited: PhotoFacts = { hasPhoto: true, online: true, room: room('h'), roomsLive: true, owner: null, isOwner: false }
const owner: PhotoFacts = { hasPhoto: true, online: true, room: undefined, roomsLive: false, owner: { ownerPhoto: 'o', others: true }, isOwner: true }

test('an invited person and the owner are told when the group really shows their photo', () => {
  assert.equal(photoHere(invited), 'yes')
  assert.equal(photoHere(owner), 'yes')
})

test('each missing condition alone keeps the line away', () => {
  assert.equal(photoHere({ ...invited, hasPhoto: false }), 'no')
  assert.equal(photoHere({ ...owner, hasPhoto: false }), 'no')
  // Others have a photo, the reader's own entry has none: an older host, or a photo paused or removed.
  assert.equal(photoHere({ ...invited, room: room() }), 'no')
  assert.equal(photoHere({ ...invited, room: { members: undefined } }), 'no')
  assert.equal(photoHere({ ...invited, room: undefined }), 'no')
  assert.equal(photoHere({ ...owner, owner: { ownerPhoto: null, others: true } }), 'no')
  // A host from before photos answers `people` without the field.
  assert.equal(photoHere({ ...owner, owner: { ownerPhoto: undefined as unknown as null, others: true } }), 'no')
  assert.equal(photoHere({ ...owner, owner: { ownerPhoto: 'o', others: false } }), 'no')
})

test('nothing is decided offline, from the mirror, or before the owner has both answers', () => {
  assert.equal(photoHere({ ...invited, online: false }), 'unknown')
  assert.equal(photoHere({ ...owner, online: false }), 'unknown')
  assert.equal(photoHere({ ...invited, roomsLive: false }), 'unknown')
  assert.equal(photoHere({ ...owner, owner: null }), 'unknown')
})

const row = (createdAt: number) => ({ kind: 'entry', entry: { createdAt } })

test('the line follows the newest message until counted, then what arrives goes under it', () => {
  const items = [row(1), row(2)]
  assert.equal(noticeIndex(items, null), 2)
  assert.equal(noticeIndex([...items, row(3)], null), 3)
  assert.equal(noticeIndex(items, 2), 2)
  assert.equal(noticeIndex([...items, row(3)], 2), 2)
  assert.equal(noticeIndex([], null), 0)
})

test("a later day's separator and a topic's title stay with the message under them", () => {
  assert.equal(noticeIndex([row(1), { kind: 'separator', date: 3 }, row(3)], 1), 1)
  assert.equal(noticeIndex([row(1), { kind: 'topicDivider' }, { kind: 'topic', root: { createdAt: 3 } }], 1), 1)
})

/** Web Locks as two windows of one browser see them. */
function sharedLocks() {
  const held = new Set<string>()
  return {
    request: async (name: string, _options: unknown, run: (lock: object | null) => unknown) => {
      if (held.has(name)) return run(null)
      held.add(name)
      try {
        return await run({ name })
      } finally {
        held.delete(name)
      }
    },
  } as unknown as LockManager
}

for (const [how, locks] of [['Web Locks', sharedLocks()], ['no Web Locks', null]] as const) {
  test(`one window holds the line at a time, and another may after it lets go (${how})`, async () => {
    const first = await claim(`${PHOTO_TOLD}a`, locks)
    assert.ok(first)
    assert.equal(await claim(`${PHOTO_TOLD}a`, locks), null)
    // Another account has its own.
    assert.ok(await claim(`${PHOTO_TOLD}b`, locks))
    first()
    await new Promise((r) => setTimeout(r, 0))
    assert.ok(await claim(`${PHOTO_TOLD}a`, locks))
  })
}

test('sign-out wipes everything but who was told', () => {
  const data = new Map([[`${PHOTO_TOLD}a`, '1'], ['kith.drafts', 'a private draft'], [`${PHOTO_TOLD}b`, '1']])
  clearKeepingTold({
    get length() {
      return data.size
    },
    key: (i: number) => [...data.keys()][i] ?? null,
    clear: () => data.clear(),
    setItem: (k: string, v: string) => void data.set(k, v),
  } as unknown as Storage)
  assert.deepEqual([...data.keys()].sort(), [`${PHOTO_TOLD}a`, `${PHOTO_TOLD}b`])
})
