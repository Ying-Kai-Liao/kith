import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { parseInviteLink } from '../../shared/invite.ts'
import { fetchInvitePreview, GET_APP_URL, invitePageLink, itemTag, loadPreview, pickDoneTarget, previewView, groupSeesLine, trustLine } from './invite-preview-logic.ts'

test('the done target is the first item matching a bot by name, else null', () => {
  const items = [{ name: 'Finance' }, { name: 'Family' }]
  assert.equal(pickDoneTarget(items, [{ id: 'b1', name: 'Other' }]), null)
  assert.equal(pickDoneTarget(items, [{ id: 'b2', name: 'family ' }, { id: 'b3', name: 'FINANCE' }]), 'b3')
  assert.equal(pickDoneTarget([], [{ id: 'b1', name: 'Finance' }]), null)
})

// The known answer of serve/host/src/api/invite_preview.rs (KAT_CT): the Mac seals, this page opens.
const kat = {
  link: { computerId: 'cmp_9z', inviteId: 'inv_00ff', token: 'tok-AbC_123' },
  sealed: { nonce: 'AAECAwQFBgcICQoL', ct: '0xDDbNK3qAtRKQFJWapvjtwvNclsOZov8kqkkizQaxA1fMYYwAOdi2Dy93MQyc4xw1Lu1I79wv4f4e4goZQ1Ccs5/IF8LWWtpegOAlWJRndL2yvWSe5NU67yGxDwk1Br' },
  content: { v: 1, ownerName: 'Kai', computerName: '', note: 'hi', expiresAt: 0, items: [] },
}
async function seal(link: typeof kat.link, content: unknown) {
  const e = new TextEncoder()
  const ikm = await crypto.subtle.importKey('raw', e.encode(link.token), 'HKDF', false, ['deriveKey'])
  const key = await crypto.subtle.deriveKey({ name: 'HKDF', hash: 'SHA-256', salt: e.encode(link.inviteId), info: e.encode('kith invite preview v1') }, ikm, { name: 'AES-GCM', length: 256 }, false, ['encrypt'])
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const ct = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: e.encode(`${link.computerId}/${link.inviteId}`) }, key, e.encode(JSON.stringify(content)))
  return { nonce: Buffer.from(iv).toString('base64'), ct: Buffer.from(ct).toString('base64') }
}
const answering = (status: number, body: unknown, seen: { url: string; init?: RequestInit }[] = []) =>
  (async (url: string | URL | Request, init?: RequestInit) => {
    seen.push({ url: String(url), init })
    return new Response(JSON.stringify(body), { status })
  }) as typeof fetch

test('the preview is fetched by ids only and opened with the token on this device', async () => {
  const seen: { url: string; init?: RequestInit }[] = []
  const got = await fetchInvitePreview('https://cloud.example/', kat.link, answering(200, { state: 'live', preview: kat.sealed }, seen))
  assert.deepEqual(got, { state: 'live', preview: kat.content })
  assert.equal(seen.length, 1)
  assert.equal(seen[0].url, 'https://cloud.example/v1/invites/cmp_9z/inv_00ff/preview')
  assert.deepEqual(seen[0].init, { credentials: 'omit', cache: 'no-store', referrerPolicy: 'no-referrer' })
  assert.ok(!JSON.stringify(seen).includes(kat.link.token))
})

test('a preview that is missing or cannot be opened leaves the state with no content', async () => {
  const get = (link: typeof kat.link, preview: unknown) => fetchInvitePreview('https://cloud.example', link, answering(200, { state: 'used', preview }))
  assert.deepEqual(await get(kat.link, null), { state: 'used', preview: null })
  assert.deepEqual(await get({ ...kat.link, token: 'tok-AbC_124' }, kat.sealed), { state: 'used', preview: null })
  assert.deepEqual(await get({ ...kat.link, computerId: 'cmp_8z' }, kat.sealed), { state: 'used', preview: null })
  assert.deepEqual(await get(kat.link, { nonce: '!!', ct: '??' }), { state: 'used', preview: null })
  // Opened, but not the shape the page draws.
  assert.deepEqual(await get(kat.link, await seal(kat.link, { v: 1, items: [] })), { state: 'used', preview: null })
})

test('a used invite still gives its content, for the screen after the join', async () => {
  const got = await fetchInvitePreview('https://cloud.example', kat.link, answering(200, { state: 'used', preview: kat.sealed }))
  assert.equal(got?.preview?.ownerName, 'Kai')
})

test('an unknown invite or a cloud that cannot be reached gives nothing', async () => {
  assert.equal(await fetchInvitePreview('https://cloud.example', kat.link, answering(404, {})), null)
  const down = (async () => Promise.reject(new TypeError('offline'))) as typeof fetch
  assert.equal(await loadPreview(() => fetchInvitePreview('https://cloud.example', kat.link, down)), null)
})

// The /i/ page's own script: the web client says the same words.
const pagesSrc = readFileSync(new URL('../../../../../serve/cloud/src/routes/pages.ts', import.meta.url), 'utf8')

test('a live invite shows its content; one with none shows the generic invite', () => {
  assert.deepEqual(previewView({ state: 'live', preview: kat.content }), { kind: 'ready', preview: kat.content })
  assert.deepEqual(previewView({ state: 'unknown', preview: kat.content }), { kind: 'ready', preview: kat.content })
  assert.deepEqual(previewView({ state: 'live', preview: null }), { kind: 'fallback' })
  assert.deepEqual(previewView(null), { kind: 'fallback' })
})

test('expired, used and cancelled say what the /i/ page says, whether or not there is content', () => {
  for (const state of ['expired', 'used', 'cancelled'] as const) {
    for (const preview of [kat.content, null]) {
      const view = previewView({ state, preview })
      assert.equal(view.kind, 'gone')
      if (view.kind !== 'gone') continue
      assert.ok(pagesSrc.includes(`${state}:"${view.sentence}"`), view.sentence)
      assert.equal(!!view.again, state === 'used')
    }
  }
})

test('the tags and the trust line are those of the /i/ page', () => {
  assert.equal(itemTag({ kind: 'group', name: 'n', line: 'l' }), 'Group')
  assert.equal(itemTag({ kind: 'agent', name: 'n', line: 'l', level: 'ask' }), 'Can ask')
  assert.equal(itemTag({ kind: 'agent', name: 'n', line: 'l', level: 'work' }), 'Can work')
  assert.equal(itemTag({ kind: 'agent', name: 'n', line: 'l' }), '')
  assert.equal(trustLine('Ada'), "Your chats with these agents are kept on Ada's Mac. Only join if you know Ada.")
  assert.ok(pagesSrc.includes(`"Your chats with these agents are kept on "+owner+"'s Mac. Only join if you know "+owner+"."`))
})

test('Get the app goes to our download page, with a link to copy that the app accepts', () => {
  assert.equal(GET_APP_URL, 'https://kithbot.app/download')
  const copied = invitePageLink(kat.link)
  assert.equal(copied, 'https://kithbot.app/i/cmp_9z/inv_00ff#t=tok-AbC_123')
  assert.deepEqual(parseInviteLink(copied, ['kith']), kat.link)
})

test('a join into a group says what the group sees: the photo only where photos work', () => {
  assert.equal(groupSeesLine([{ kind: 'group', name: 'Spring menu', line: '' }], true), 'Others in the group see your name and photo.')
  assert.equal(groupSeesLine([{ kind: 'group', name: 'Spring menu', line: '' }], false), 'Others in the group see your name.')
  assert.equal(groupSeesLine([{ kind: 'agent', name: 'designer', line: '' }], true), null)
})
