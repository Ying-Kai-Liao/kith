// The blocks contract (serve/contract/blocks/contract.json) as desktop and web read it: the generated file is the
// contract's, and every fixture decodes without throwing: a known block to its variant, a newer host's to what the
// contract says (A6, W3, W4).

import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readdirSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { CONTRACT_SHA256, check, decodeBlock, decodeBlocks, LIMITS, PLACES } from './blocks-contract.gen.ts'

const dir = new URL('../../../../serve/contract/blocks/', import.meta.url)
const fixtures = (sub: '' | 'compat/' | 'unknown/') =>
  readdirSync(new URL(`fixtures/${sub}`, dir))
    .filter((f) => f.endsWith('.json'))
    .sort()
    .map((f) => ({ f, ...(JSON.parse(readFileSync(new URL(`fixtures/${sub}${f}`, dir), 'utf8')) as { place: string; body: unknown[]; twin?: string }) }))
const one = (sub: 'compat/' | 'unknown/', f: string) => {
  const found = fixtures(sub).find((x) => x.f === `${f}.json`)
  assert.ok(found, f)
  return found.body[0]
}

test('blocks-contract.gen.ts is made from contract.json as it is now (else: node serve/contract/gen.mjs)', () => {
  assert.equal(createHash('sha256').update(readFileSync(new URL('contract.json', dir))).digest('hex'), CONTRACT_SHA256)
})

test("today's blocks read as the variant they name, and pass the producer check", () => {
  const all = fixtures('')
  assert.ok(all.length > 0)
  for (const { f, body, twin } of all) {
    assert.equal(twin, (body as { fallback: string }[]).map((b) => b.fallback).join('\n\n'), `${f}: its twin is its fallbacks joined`)
    for (const raw of body as { type: string }[]) {
      const block = decodeBlock(raw)
      assert.equal(block.type, raw.type, f)
      assert.deepEqual(check('Block', raw, 'producer'), [], f)
    }
    assert.equal(decodeBlocks(body).length, body.length, f)
  }
})

test("an older host's minimal blocks read, with what they leave out absent", () => {
  const all = fixtures('compat/')
  assert.ok(all.length > 0)
  for (const { f, body } of all) {
    const raw = body[0] as { type: string; fallback: string }
    const block = decodeBlock(raw)
    assert.equal(block.type, raw.type, f)
    assert.equal(block.fallback, raw.fallback, f)
    assert.equal(block.updated, undefined, f)
    assert.deepEqual(check('Block', raw, 'consumer'), [], f)
  }
})

test("a newer host's blocks degrade to what the contract says and never throw", () => {
  for (const { body } of fixtures('unknown/')) for (const raw of body) assert.doesNotThrow(() => decodeBlock(raw))
  // A type this version doesn't know, a body that doesn't read, and a chart or field kind it can't draw: the fallback.
  for (const name of ['type-new', 'chart-kind-new', 'field-kind-new', 'variant-broken']) {
    const raw = one('unknown/', name) as { type: string; fallback: string }
    const block = decodeBlock(raw)
    assert.equal(block.type, 'unknown', name)
    assert.equal(block.fallback, raw.fallback, name)
    assert.equal((block as { sentType: string }).sentType, raw.type, name)
    assert.deepEqual((block as { raw: unknown }).raw, raw, name)
  }
  // Any other word it doesn't know reads as the contract says, and the block stays what it is.
  const facts = decodeBlock(one('unknown/', 'tone-new'))
  assert.equal(facts.type, 'facts')
  if (facts.type === 'facts') assert.equal(facts.items[0].tone, 'neutral')
  const lead = decodeBlock(one('unknown/', 'lead-kind-new'))
  if (lead.type === 'rows') assert.equal(lead.items[0].lead?.kind, 'none')
  else assert.fail('lead-kind-new is rows')
  const icon = decodeBlock(one('unknown/', 'icon-new'))
  if (icon.type === 'rows') assert.equal(icon.items[0].lead?.icon, 'unknown')
  else assert.fail('icon-new is rows')
  const image = decodeBlock(one('unknown/', 'ratio-new'))
  if (image.type === 'image') assert.equal(image.ratio, 'wide')
  else assert.fail('ratio-new is an image')
  const link = decodeBlock(one('unknown/', 'link-to-new'))
  if (link.type === 'link') assert.equal(link.to, 'unknown')
  else assert.fail('link-to-new is a link')
  assert.equal(decodeBlock(one('unknown/', 'field-new')).type, 'rows', 'fields this version does not know are passed by')
})

test('one bad block in a list spoils nothing else, and what is not a list is empty', () => {
  const broken = fixtures('unknown/').find((x) => x.f === 'variant-broken.json')
  assert.ok(broken)
  assert.deepEqual(decodeBlocks(broken.body).map((b) => b.type), ['unknown', 'text'])
  assert.deepEqual(decodeBlocks({ not: 'a list' }), [])
  assert.deepEqual(decodeBlocks([null, 'x', 3, {}]).map((b) => b.type), ['unknown', 'unknown', 'unknown', 'unknown'])
})

test('the limits and places say what the contract does', () => {
  assert.equal(LIMITS['RowsBlock.items'].max, 12)
  assert.equal(PLACES.page.perPage, 20)
  assert.equal(PLACES.page.shown.rows, 6)
})
