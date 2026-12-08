import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  clampZoom, composePage, decodeText, fitScale, isMermaidCDN, navigationFor, pageIdFor, pageKind, pageTitle, pageURL, prelude, routePageURL,
} from './page-host.ts'

const bytes = (s: string) => new TextEncoder().encode(s)
const id = 'p0123456789abcdef01234567'
const known = (x: string) => x === id

test('a fragment gets the prelude in front and is otherwise untouched', () => {
  const out = composePage('html', 'a.html', bytes('<h1>Plan</h1><pre class="mermaid">graph TD;A-->B</pre>'), '/*css*/')
  assert.ok(out.startsWith('<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">'))
  assert.ok(out.includes('<style id="kith-base">/*css*/</style><script src="kith-page://host/mermaid.min.js"></script><script src="kith-page://host/page-host.js"></script>'))
  assert.ok(out.endsWith('<h1>Plan</h1><pre class="mermaid">graph TD;A-->B</pre>'))
})

test('a full page keeps its own head after the prelude', () => {
  const page = '<!doctype html><html><head><title>T</title></head><body>x</body></html>'
  assert.equal(composePage('html', 'b.html', bytes(page), ''), prelude('') + page)
})

test('markdown gets marked, highlight and the escaped source in a script', () => {
  const out = composePage('md', 'n<1>.md', bytes('# Hi\n\n<script>x</SCRIPT>'), '')
  assert.ok(out.includes('kith-page://host/marked.min.js'))
  assert.ok(out.includes('kith-page://host/highlight.min.js'))
  assert.ok(out.includes('<title>n&lt;1&gt;.md</title>'))
  assert.ok(out.includes('<script type="text/markdown" id="kith-md"># Hi\n\n<script>x<\\/script></script>'))
  // Four host scripts and the closing of kith-md: the source's own "</script" is gone.
  assert.equal(out.match(/<\/script/gi)?.length, 5)
})

test('markdown also escapes an HTML comment opener', () => {
  assert.ok(composePage('md', 'n.md', bytes('a <!-- b'), '').includes('a <\\!-- b</script>'))
})

test('text decodes as UTF-8, a BOM is dropped, and other bytes fall back to Latin-1', () => {
  assert.equal(decodeText(bytes('café')), 'café')
  assert.equal(decodeText(new Uint8Array([0xef, 0xbb, 0xbf, 0x68, 0x69])), 'hi')
  assert.equal(decodeText(new Uint8Array([0x63, 0x61, 0x66, 0xe9])), 'café')
})

test('the host serves only its listed files', () => {
  assert.deepEqual(routePageURL('kith-page://host/mermaid.min.js', known), { kind: 'host', file: 'mermaid.min.js' })
  assert.deepEqual(routePageURL('kith-page://host/page-host.css', known), { kind: 'host', file: 'page-host.css' })
  for (const bad of ['kith-page://host/secrets.json', 'kith-page://host/vendor/mermaid.min.js', 'kith-page://host/', 'kith-page://host/%2e%2e%2fpage-host.js', 'kith-page://host/toString']) {
    assert.deepEqual(routePageURL(bad, known), { kind: 'deny' }, bad)
  }
})

test('a page serves its own files and no other page', () => {
  assert.deepEqual(routePageURL(pageURL(id, 'plan.html'), known), { kind: 'page', id, file: 'plan.html' })
  assert.deepEqual(routePageURL(`kith-page://${id}/img/a.png`, known), { kind: 'page', id, file: 'img/a.png' })
  assert.deepEqual(routePageURL('kith-page://p999999999999/plan.html', known), { kind: 'deny' })
  assert.deepEqual(routePageURL('kith-page://notanid/x', () => true), { kind: 'deny' })
  assert.deepEqual(routePageURL('https://host/mermaid.min.js', known), { kind: 'deny' })
  assert.deepEqual(routePageURL('kith-page://u:p@host/mermaid.min.js', known), { kind: 'deny' })
  assert.deepEqual(routePageURL('not a url', known), { kind: 'deny' })
})

test('the navigation policy', () => {
  assert.equal(navigationFor(`kith-page://${id}/other.html#x`, id), 'allow')
  assert.equal(navigationFor('kith-page://p999999999999/x.html', id), 'deny')
  assert.equal(navigationFor('kith-page://host/page-host.js', id), 'deny')
  assert.equal(navigationFor('https://example.com/a', id), 'external')
  assert.equal(navigationFor('http://example.com/a', id), 'external')
  for (const bad of ['file:///etc/passwd', 'javascript:alert(1)', 'data:text/html,hi', 'mailto:a@b.c', 'kith://x', 'about:blank', '']) {
    assert.equal(navigationFor(bad, id), 'deny', bad)
  }
})

test('the mermaid CDN pattern matches the usual copies and not other scripts', () => {
  for (const url of [
    'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.min.js',
    'https://cdn.jsdelivr.net/npm/mermaid@10.9.1/dist/mermaid.esm.min.mjs',
    'https://unpkg.com/mermaid/dist/mermaid.js',
  ]) assert.ok(isMermaidCDN(url), url)
  assert.ok(!isMermaidCDN('https://example.com/app.js'))
  assert.ok(!isMermaidCDN('kith-page://host/mermaid.min.js'))
})

test('page kind, title and id', async () => {
  assert.equal(pageKind('Plan.HTML'), 'html')
  assert.equal(pageKind('notes.md'), 'md')
  assert.equal(pageKind('photo.png'), null)
  assert.equal(pageTitle('html', 'a.html', bytes('<head><title> Plan &amp; review </title>')), 'Plan & review')
  assert.equal(pageTitle('html', 'a.html', bytes('<p>none</p>')), 'a.html')
  assert.equal(pageTitle('md', 'n.md', bytes('---\nx: 1\n---\n\nintro\n\n# Sign-in notes\n')), 'Sign-in notes')
  assert.equal(pageTitle('md', 'n.md', bytes('no heading')), 'n.md')
  const a = await pageIdFor('file-1')
  assert.equal(a, await pageIdFor('file-1'))
  assert.notEqual(a, await pageIdFor('file-2'))
  assert.match(a, /^p[a-z0-9]{24}$/)
})

test('zoom stays between 1x and 6x of the fit', () => {
  assert.equal(clampZoom(0.2), 1)
  assert.equal(clampZoom(99), 6)
  assert.equal(clampZoom(2.5), 2.5)
  assert.equal(fitScale(1000, 500, 500, 500), 0.5)
  assert.equal(fitScale(0, 0, 500, 500), 1)
})
