import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  filesWord, fitStem, graphemes, groupFiles, kindOf, limitFiles, lineShows, mergeFiles, metaWord, shorten, sizeWord, splitName,
  type FileItem, type HostFile,
} from './files.ts'

const file = (name: string, changedAt = 0, over: Partial<HostFile> = {}): HostFile => ({ id: name, name, kind: 'file', changedAt, ...over })

test('a project on two computers is one list, newest first, each item keeping its computer, the totals added', () => {
  const merged = mergeFiles([
    { computerId: 'mac', files: [file('a', 9), file('b', 3)], total: 128 },
    { computerId: 'mini', files: [file('c', 5), file('a2', 3)], total: 2 },
  ])
  assert.deepEqual(merged.files.map((f) => `${f.computerId}:${f.name}`), ['mac:a', 'mini:c', 'mini:a2', 'mac:b'])
  assert.equal(merged.total, 130)
})

test('the extension is kept whole; a folder and a very long extension have none', () => {
  assert.deepEqual(splitName('Booth loop 60s.mp4', false), { stem: 'Booth loop 60s', ext: '.mp4' })
  assert.deepEqual(splitName('release-0.1.5', true), { stem: 'release-0.1.5', ext: '' })
  assert.deepEqual(splitName('Makefile', false), { stem: 'Makefile', ext: '' })
  assert.deepEqual(splitName('notes.backupfromyesterday', false), { stem: 'notes.backupfromyesterday', ext: '' })
  assert.deepEqual(splitName('.env', false), { stem: '.env', ext: '' })
})

test('a long stem loses its middle: 55% from the start, the rest from the end, never part of a character', () => {
  const max = (n: number) => (s: string) => graphemes(s).length <= n
  assert.equal(fitStem('short', max(10)), 'short')
  assert.equal(fitStem('prompt-trim-2026-12-27', max(16)), 'prompt-tr…-12-27')
  assert.equal(fitStem('心安衛士_簡報版_83s_暫用旁白美佳', max(10)), '心安衛士_…旁白美佳')
  const family = '👨‍👩‍👧'
  assert.equal(shorten(graphemes(family.repeat(6)), 4), `${family.repeat(3)}…${family}`)
  // Nothing fits: one character stays.
  assert.equal(fitStem('abcdef', () => false), 'a…')
})

test('a row says the kind, then the size or the files inside', () => {
  const words = ['x.MP4', 'x.heic', 'x.pdf', 'x.md', 'x.html', 'x.csv', 'x.m4a', 'x.log', 'x.app', 'x'].map((n) => kindOf(file(n)).word)
  assert.deepEqual(words, ['Video', 'Picture', 'PDF', 'Document', 'Page', 'Data', 'Audio', 'Text', 'File', 'File'])
  assert.deepEqual([0, 40, 6000, 84_000, 999_600, 1_200_000, 38_000_000, 2_100_000_000].map(sizeWord), ['0 KB', '0.1 KB', '6 KB', '84 KB', '1 MB', '1.2 MB', '38 MB', '2.1 GB'])
  assert.equal(metaWord(file('a.mp4', 0, { size: 24_000_000 })), 'Video · 24 MB')
  assert.equal(metaWord(file('d', 0, { kind: 'folder', count: 9 })), 'Folder · 9 files')
  assert.equal(metaWord(file('d', 0, { kind: 'folder', count: 2000, countMore: true })), 'Folder · 2,000+ files')
  assert.equal(metaWord(file('d', 0, { kind: 'folder' })), 'Folder')
  assert.equal(filesWord(1), '1 file')
})

test('all files by day: today, the seven days before it, earlier; a search keeps the names', () => {
  const now = new Date(2026, 11, 27, 15).getTime()
  const day = (back: number, hour = 12) => new Date(2026, 11, 27 - back, hour).getTime()
  const items = [file('today', day(0, 0)), file('yesterday', day(1, 23)), file('seven', day(7, 0)), file('eight', day(8, 23))]
  const all = items.map((f) => ({ ...f, computerId: 'mac' }) as FileItem)
  const shape = (groups: ReturnType<typeof groupFiles>) => groups.map((g) => `${g.title}:${g.files.map((f) => f.name).join()}`)
  assert.deepEqual(shape(groupFiles(all, now)), ['Today:today', 'This week:yesterday,seven', 'Earlier:eight'])
  assert.deepEqual(shape(groupFiles(all, now, ' SEV ')), ['This week:seven'])
  assert.deepEqual(shape(limitFiles(groupFiles(all, now), 2)), ['Today:today', 'This week:yesterday'])
})

test("Work's line: files that come with the topics show, later ones wait for the next read", () => {
  const topicsAt = 10_000
  assert.equal(lineShows({ firstAt: 500, firstRead: 1 }, 1, topicsAt), true)
  assert.equal(lineShows({ firstAt: 11_900, firstRead: 1 }, 1, topicsAt), true)
  assert.equal(lineShows({ firstAt: 12_100, firstRead: 1 }, 1, topicsAt), false)
  assert.equal(lineShows({ firstAt: 12_100, firstRead: 1 }, 2, topicsAt), true)
})
