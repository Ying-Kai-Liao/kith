// node --test scripts/notices/generate.test.mjs
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, test } from 'node:test'

// Read when the module loads: these tests must not find, or leave, anything in the real cache.
const cache = mkdtempSync(join(tmpdir(), 'kith-notices-test-'))
process.env.NOTICES_CACHE = cache
after(() => rmSync(cache, { recursive: true, force: true }))
const { cached, detect, evalSpdx } = await import('./generate.mjs')

const status = (e) => evalSpdx(e).status

test('permissive licenses pass', () => {
  for (const id of ['MIT', 'Apache-2.0', 'BSD-3-Clause', 'ISC', 'MPL-2.0', 'Zlib', 'Unicode-3.0', '0BSD', 'CC0-1.0', 'Unlicense', 'BSL-1.0', 'OFL-1.1']) assert.equal(status(id), 'allowed', id)
})

test('copyleft and non-commercial licenses are denied', () => {
  for (const id of ['GPL-3.0-only', 'GPL-2.0+', 'AGPL-3.0', 'SSPL-1.0', 'BUSL-1.1', 'Commons-Clause', 'CC-BY-NC-4.0', 'UNLICENSED']) assert.equal(status(id), 'denied', id)
})

test('LGPL needs a review, unknown ids and a missing license do not pass', () => {
  assert.equal(status('LGPL-2.1-or-later'), 'review')
  assert.equal(status('Made-Up-1.0'), 'unknown')
  assert.equal(status(''), 'unknown')
})

test('OR takes the best branch, AND the worst, WITH keeps the base license', () => {
  assert.deepEqual(evalSpdx('GPL-3.0-only OR MIT'), { status: 'allowed', ids: ['MIT'] })
  assert.equal(status('MIT AND GPL-3.0-only'), 'denied')
  assert.equal(status('(MIT OR Apache-2.0) AND ISC'), 'allowed')
  assert.equal(status('Apache-2.0 WITH LLVM-exception'), 'allowed')
  assert.equal(status('MIT/Apache-2.0'), 'allowed')
  assert.deepEqual(evalSpdx('Apache-2.0 OR MIT').ids, ['MIT'])
})

test('license text is recognised', () => {
  assert.equal(detect('Permission is hereby granted, free of charge, to any person'), 'MIT')
  assert.equal(detect('Apache License\n Version 2.0, January 2004'), 'Apache-2.0')
  assert.equal(detect('GNU GENERAL PUBLIC LICENSE Version 3'), 'GPL-3.0')
})

/** `cached` against these answers, one per request: a status, or an Error the network throws. No pause between tries. */
async function fetching(t, key, answers) {
  let asked = 0
  t.mock.method(globalThis, 'fetch', async () => {
    const answer = answers[asked++]
    if (answer instanceof Error) throw answer
    return new Response(answer === 200 ? 'the text' : 'an error page', { status: answer })
  })
  const got = await cached('https://example.test/LICENSE', key, [0, 0, 0]).then((b) => b?.toString() ?? null, (e) => e)
  return { got, asked }
}

test('a fetch that fails for a moment is tried again', async (t) => {
  const down = new TypeError('fetch failed')
  assert.deepEqual(await fetching(t, 'moment', [down, 503, 429, 200]), { got: 'the text', asked: 4 })
})

test('only a 404 means there is no such file', async (t) => {
  assert.deepEqual(await fetching(t, 'absent', [404]), { got: null, asked: 1 })
})

test('a fetch that keeps failing says so, and is not kept', async (t) => {
  const { got, asked } = await fetching(t, 'down', [500, 500, 500, 500])
  assert.match(String(got), /cannot fetch https:\/\/example\.test\/LICENSE: HTTP 500/)
  assert.equal(asked, 4)
  t.mock.restoreAll()
  assert.equal((await fetching(t, 'down', [200])).got, 'the text')
})

test('the network error is named', async (t) => {
  const down = () => new TypeError('fetch failed', { cause: new Error('getaddrinfo ENOTFOUND') })
  const { got } = await fetching(t, 'network', [down(), down(), down(), down()])
  assert.match(String(got), /cannot fetch .*: fetch failed \(getaddrinfo ENOTFOUND\)/)
})

test('another refusal is not tried again and is not "no license"', async (t) => {
  const { got, asked } = await fetching(t, 'refused', [403])
  assert.match(String(got), /cannot fetch .*: HTTP 403/)
  assert.equal(asked, 1)
})
