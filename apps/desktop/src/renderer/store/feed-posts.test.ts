import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { HostClient } from '../client/host-client.ts'
import { FeedPosts } from './feed-posts.ts'

const post = (id: string, updatedAt: number, over: Record<string, unknown> = {}) => ({ id, updatedAt, hidden: false, ...over })
type Calls = { feed?: (p: { before?: number }) => Promise<unknown>; hidePost?: (p: { id: string; hidden: boolean }) => Promise<unknown> }
const make = (client: Calls) => {
  let changes = 0
  const store = new FeedPosts(() => changes++, (op) => op(client as unknown as HostClient))
  return { store, changes: () => changes }
}
const ids = (s: FeedPosts) => s.posts.map((p) => p.id)

test('the first page is kept newest first and announced', async () => {
  const { store, changes } = make({ feed: async () => ({ posts: [post('a', 1), post('b', 3), post('c', 2)], next: null }) })
  await store.load()
  assert.deepEqual(ids(store), ['b', 'c', 'a'])
  assert.equal(store.loaded, true)
  assert.equal(changes(), 1)
})

test('a failing call or a host without feed keeps the list as it was', async () => {
  let fail = false
  const { store, changes } = make({ feed: async () => { if (fail) throw new Error('unknown method'); return { posts: [post('a', 1)], next: null } } })
  await store.load()
  fail = true
  await store.load()
  await store.loadMore()
  assert.deepEqual(ids(store), ['a'])
  assert.equal(changes(), 1)
  const old = make({ feed: async () => { throw new Error('unknown method') } })
  await old.store.load()
  assert.deepEqual(old.store.posts, [])
  assert.equal(old.store.loaded, false)
})

test('older pages are asked with before = next and added once each', async () => {
  const asked: (number | undefined)[] = []
  const { store } = make({
    feed: async ({ before }) => {
      asked.push(before)
      return before === undefined ? { posts: [post('a', 30), post('b', 20)], next: 20 } : { posts: [post('b', 20), post('c', 10)], next: null }
    },
  })
  await store.load()
  assert.equal(store.next, 20)
  await store.loadMore()
  assert.deepEqual(asked, [undefined, 20])
  assert.deepEqual(ids(store), ['a', 'b', 'c'])
  assert.equal(store.next, null)
  await store.loadMore()
  assert.equal(asked.length, 2)
})

test('a refresh keeps the older pages already read and takes the changed head', async () => {
  let head = [post('a', 30), post('b', 20)]
  const { store } = make({ feed: async ({ before }) => (before === undefined ? { posts: head, next: 20 } : { posts: [post('c', 10)], next: null }) })
  await store.load()
  await store.loadMore()
  head = [post('d', 40), post('a', 35), post('b', 20)]
  await store.load()
  assert.deepEqual(ids(store), ['d', 'a', 'b', 'c'])
  assert.equal(store.posts.find((p) => p.id === 'a')?.updatedAt, 35)
  // A post hidden elsewhere leaves with the next refresh.
  head = [post('d', 40), post('b', 20)]
  await store.load()
  assert.deepEqual(ids(store), ['d', 'b', 'c'])
})

test('paging while a refresh lands adds no post twice', async () => {
  let release: () => void = () => {}
  const gate = new Promise<void>((r) => (release = r))
  const { store } = make({
    feed: async ({ before }) => {
      if (before === undefined) return { posts: [post('a', 30), post('b', 20)], next: 20 }
      await gate
      return { posts: [post('b', 20), post('c', 10)], next: null }
    },
  })
  await store.load()
  const paging = store.loadMore()
  await store.load()
  release()
  await paging
  assert.deepEqual(ids(store), ['a', 'b', 'c'])
})

test('hide removes at once, calls the host once, and a refusal brings the post back', async () => {
  const calls: unknown[] = []
  let refuse = false
  const { store } = make({
    feed: async () => ({ posts: [post('a', 2), post('b', 1)], next: null }),
    hidePost: async (p) => { calls.push(p); if (refuse) throw new Error('no'); return {} },
  })
  await store.load()
  const first = store.hide('a')
  const second = store.hide('a')
  assert.deepEqual(ids(store), ['b'])
  await Promise.all([first, second])
  assert.deepEqual(calls, [{ id: 'a', hidden: true }])
  refuse = true
  await store.hide('b')
  assert.deepEqual(ids(store), ['b'])
})

test('hidden posts the host still lists are not shown', async () => {
  const { store } = make({ feed: async () => ({ posts: [post('a', 2, { hidden: true }), post('b', 1)], next: null }) })
  await store.load()
  assert.deepEqual(ids(store), ['b'])
})
