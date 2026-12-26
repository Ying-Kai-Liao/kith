import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fetchedName, openRule, type Found } from './open-rule.ts'

const rule = (name: string, over: Partial<Found> = {}) => openRule({ name, folder: false, executable: false, alias: false, bundled: false, ...over })

test('documents, pictures, video, pages and data files open', () => {
  for (const name of ['a.md', 'a.PDF', 'a.docx', 'a.png', 'a.svg', 'a.mp4', 'a.html', 'a.csv', 'a.json', '心安衛士.mp4', 'a.b.pages']) assert.equal(rule(name), 'open', name)
})

test('anything that could run is only shown', () => {
  const names = ['a.app', 'a.command', 'a.sh', 'a.scpt', 'a.pkg', 'a.dmg', 'a.jar', 'a.workflow', 'a.terminal', 'a.webloc', 'a.inetloc', 'a.fileloc', 'a.url',
    'a.py', 'a.js', 'a.docm', 'a.xlsm', 'a.zip', 'a.mobileconfig', 'a.unknown', 'Makefile', '.hidden', 'a.pdf.command', 'a.pdf ', 'a.']
  for (const name of names) assert.equal(rule(name), 'reveal', name)
  assert.equal(rule('a.pdf', { executable: true }), 'reveal')
  assert.equal(rule('a.pdf', { alias: true }), 'reveal')
})

test('a folder opens in Finder unless it is a bundle', () => {
  const folder = (name: string, bundled = false) => rule(name, { folder: true, bundled })
  assert.equal(folder('daily-review'), 'open')
  assert.equal(folder('release-0.1.5'), 'open')
  assert.equal(folder('Thing.app'), 'reveal')
  assert.equal(folder('x.workflow'), 'reveal')
  assert.equal(folder('x.anything'), 'reveal')
  assert.equal(folder('plain', true), 'reveal')
})

test("another computer's name is one name inside our folder", () => {
  assert.equal(fetchedName('Booth loop 60s.mp4'), 'Booth loop 60s.mp4')
  assert.equal(fetchedName('../../etc/passwd'), '_.._etc_passwd')
  assert.equal(fetchedName('..'), 'file')
  assert.equal(fetchedName('.'), 'file')
  assert.equal(fetchedName(''), 'file')
  assert.equal(fetchedName('a\\b:c\x00d.txt'), 'a_b_c_d.txt')
  assert.equal(fetchedName('.zshrc'), 'zshrc')
  const long = fetchedName(`${'字'.repeat(120)}.pdf`)
  assert.ok(new TextEncoder().encode(long).length <= 200)
  assert.ok(long.endsWith('.pdf'))
  assert.ok(new TextEncoder().encode(fetchedName(`a.${'x'.repeat(400)}`)).length <= 200)
})
