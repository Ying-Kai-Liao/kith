import type { Feed, Post, Received } from '@shared/host-contract.gen'
import type { HostClient } from '../client/host-client'

export type FeedPost = Received<Post>

/** Newest `updatedAt` first; the id breaks a tie so the order doesn't flicker. */
const newest = (a: FeedPost, b: FeedPost) => (a.updatedAt !== b.updatedAt ? b.updatedAt - a.updatedAt : a.id < b.id ? -1 : 1)

/**
 * The owner's Feed posts on one computer: the first page, then older ones on request (`before` = the last page's
 * `next`). Owner only. A computer that is away, or a host without `feed`, leaves the list as it was.
 */
export class FeedPosts {
  posts: FeedPost[] = []
  /** The `before` of the page after the last one read; null once the oldest post is in. */
  next: number | null = null
  loaded = false
  /** A first read has come back, with posts or not (a host without Feed answers an error): the empty note may show. */
  tried = false
  loadingMore = false
  version = 0

  private readonly changed: () => void
  private readonly link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>
  private hiding = new Set<string>()

  constructor(changed: () => void, link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>) {
    this.changed = changed
    this.link = link
  }

  /**
   * Reads the first page again. It replaces the posts it covers (so a hidden or changed one goes or updates) and keeps
   * the older pages already read, so a refresh never throws away how far the reader has scrolled.
   */
  async load() {
    let page: Received<Feed>
    try {
      page = await this.link((c) => c.feed({}))
    } catch {
      if (!this.tried) {
        this.tried = true
        this.touch()
      }
      return
    }
    const fresh = this.visible(page.posts)
    const more = page.next ?? null
    const oldest = fresh.reduce((t, p) => Math.min(t, p.updatedAt), Infinity)
    // A full first page covers everything newer than its oldest post; a short one covers the whole list.
    const kept = more === null ? [] : this.posts.filter((p) => p.updatedAt < oldest && !fresh.some((f) => f.id === p.id))
    this.posts = [...fresh, ...kept].sort(newest)
    if (more === null) this.next = null
    else if (!kept.length || this.next === null) this.next = more
    this.loaded = true
    this.tried = true
    this.touch()
  }

  /** The page after the last one read. One at a time; nothing when there is no older page. */
  async loadMore() {
    const before = this.next
    if (before === null || this.loadingMore) return
    this.loadingMore = true
    this.touch()
    try {
      const page = await this.link((c) => c.feed({ before }))
      const have = new Set(this.posts.map((p) => p.id))
      // A refresh may have landed meanwhile: a post already held is not added twice.
      this.posts = [...this.posts, ...this.visible(page.posts).filter((p) => !have.has(p.id))].sort(newest)
      // Only the page we asked for moves the cursor: a refresh in between may already have moved it past this one.
      if (this.next === before) this.next = page.next ?? null
    } catch {
      // The list stays; Earlier can be tried again.
    }
    this.loadingMore = false
    this.touch()
  }

  /** Hides a post: gone at once, and back when the host refuses. A second Hide of the same post does nothing. */
  async hide(id: string) {
    const post = this.posts.find((p) => p.id === id)
    if (!post || this.hiding.has(id)) return
    this.hiding.add(id)
    this.posts = this.posts.filter((p) => p.id !== id)
    this.touch()
    try {
      await this.link((c) => c.hidePost({ id, hidden: true }))
    } catch {
      if (!this.posts.some((p) => p.id === id)) this.posts = [...this.posts, post].sort(newest)
      this.touch()
    } finally {
      this.hiding.delete(id)
    }
  }

  private visible(posts: FeedPost[]) {
    return posts.filter((p) => !p.hidden && !this.hiding.has(p.id))
  }

  private touch() {
    this.version++
    this.changed()
  }
}
