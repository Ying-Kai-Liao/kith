import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { findLinks } from './links.ts'
import { isSafeExternalURL } from './navigation.ts'

const cases = JSON.parse(readFileSync(new URL('./link-cases.json', import.meta.url), 'utf8')) as { text: string; links: string[] }[]

test('every case the two apps share', () => {
  for (const c of cases) assert.deepEqual(findLinks(c.text).map((l) => l.text), c.links, c.text)
})

test('what opens is only ever http or https, and where it was typed', () => {
  for (const c of cases) {
    for (const link of findLinks(c.text)) {
      assert.match(link.href, /^https?:\/\//)
      assert.ok(isSafeExternalURL(link.href))
      assert.equal(c.text.slice(link.start, link.start + link.text.length), link.text)
    }
  }
  assert.equal(findLinks('www.northgate.example')[0]!.href, 'https://www.northgate.example')
  assert.equal(findLinks('HTTP://a.example')[0]!.href, 'http://a.example')
})

test('a long message is read in step with its length', () => {
  const address = 'https://northgate.example/a'
  const text = address + ')'.repeat(16_384)
  // Processor time, so a busy machine doesn't count. This takes a few milliseconds.
  const before = process.cpuUsage()
  const links = findLinks(text).map((l) => l.text)
  const { user, system } = process.cpuUsage(before)
  assert.deepEqual(links, [address])
  assert.ok(user + system < 500_000, `${(user + system) / 1000} ms`)
})
