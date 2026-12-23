import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chipOf, middleEllipsis, defaultFolderOf, needsConfirm, normalizeFolder, pickerSections, projectAt, projectIdFromName, roomChipOf, roomConfirm, roomFolderOf, roomProjectsOrder, selectionOfRecent, roomProjectNote, roomJoiningNote } from './place-folders.ts'

test('a folder name becomes a lowercase-kebab project id', () => {
  assert.equal(projectIdFromName('My Project_v2'), 'my-project-v2')
  assert.equal(projectIdFromName('  --Kith App--  '), 'kith-app')
  assert.equal(projectIdFromName('Café Ünï'), 'cafe-uni')
  assert.equal(projectIdFromName('日本語'), '')
})

test('the picker lists projects first with missing ones disabled, and marks the current pick', () => {
  const projects = [
    { id: 'hq', path: '/h/hq', paths: ['/h/hq'], parent: null, exists: true },
    { id: 'old', path: null, paths: [], parent: null, exists: false },
  ]
  const recent = [{ path: '/h/x', name: 'x', project: null }, { path: '/h/hq', name: 'hq', project: 'hq' }]
  const current = { kind: 'project' as const, project: 'hq', path: '/h/hq', name: 'hq', inherited: false }
  const s = pickerSections(projects, recent, current)
  assert.deepEqual(s.projects.map((p) => [p.id, p.disabled, p.current]), [['hq', false, true], ['old', true, false]])
  assert.deepEqual(s.recent.map((r) => r.current), [false, true])
  assert.ok(pickerSections(projects, recent, { ...current, inherited: true }).projects.every((p) => !p.current), 'an inherited folder is nobody’s pick')
})

test('a recent project is picked by id, a plain folder by path', () => {
  assert.deepEqual(selectionOfRecent({ path: '/a', project: 'a' }), { project: 'a' })
  assert.deepEqual(selectionOfRecent({ path: '/a', project: null }), { folder: '/a' })
})

test('a folder is a registered project by the listing or by the registry', () => {
  const projects = [{ id: 'hq', path: '/h/hq', paths: ['/h/hq', '/v/hq'], parent: null, exists: true }]
  assert.equal(projectAt('/v/hq/', projects), 'hq')
  assert.equal(projectAt('/h/other', projects), null)
  assert.equal(projectAt('/h/other', projects, 'o'), 'o')
})

test('an older host without folder reads as absent; the chip names the place', () => {
  assert.equal(normalizeFolder(undefined), null)
  assert.equal(normalizeFolder({ kind: 'weird' }), null)
  const f = normalizeFolder({ kind: 'workspace', path: null, inherited: true })!
  assert.equal(f.name, 'Workspace')
  assert.equal(chipOf(f).icon, 'house.fill')
  assert.equal(chipOf({ kind: 'project', project: 'hq', path: '/h/hq', name: 'hq', inherited: false }).icon, 'arrow.triangle.branch')
})

test('only a place with messages asks before a fresh session', () => {
  assert.equal(needsConfirm(0), false)
  assert.equal(needsConfirm(3), true)
})

test('a new task starts in the bot’s default, not in the chat’s own pick', () => {
  const chat = { kind: 'project' as const, project: 'beta', path: '/b', name: 'beta', inherited: false }
  const base = { folder: chat, project: 'alpha', cwd: '/w', managedWorkspace: false }
  assert.equal(defaultFolderOf(base)?.name, 'alpha')
  assert.equal(defaultFolderOf({ ...base, project: null })?.name, 'w')
  assert.equal(defaultFolderOf({ ...base, project: null, managedWorkspace: true })?.kind, 'workspace')
  assert.equal(defaultFolderOf({ ...base, folder: null }), null)
})

test('middleEllipsis keeps the start and the end of a long name', () => {
  assert.equal(middleEllipsis('short', 10), 'short')
  const cut = middleEllipsis('a-very-long-project-folder-name-v2', 16)
  assert.equal(Array.from(cut).length, 16)
  assert.ok(cut.startsWith('a-very-') && cut.endsWith('-name-v2'.slice(-7)) && cut.includes('…'))
  assert.equal(chipOf({ kind: 'folder', path: '/x', name: 'x'.repeat(60), inherited: false }).label.length, 26)
})

test('the room chip is muted with no pick, the project with a branch once picked, a warning while missing', () => {
  const none = roomChipOf({ kind: 'workspace', path: null, name: 'Each agent\'s folder', inherited: true })
  assert.deepEqual([none.label, none.icon, none.tone], ["Each agent's folder", 'folder', 'tertiary'])
  assert.equal(none.aria, "Room project: each agent's folder. Choose a project")
  const picked = roomChipOf({ kind: 'project', project: 'kith', path: '/h/kith', name: 'kith', inherited: false })
  assert.deepEqual([picked.label, picked.icon, picked.tone, picked.aria], ['kith', 'arrow.triangle.branch', 'secondary', 'Room project: kith. Change'])
  const missing = roomChipOf({ kind: 'project', project: 'gone', path: null, name: 'gone', inherited: false, missing: true })
  assert.deepEqual([missing.icon, missing.tone], ['exclamationmark.triangle', 'attention'])
  assert.equal(roomChipOf({ kind: 'project', project: 'kith-desktop-release-notes-and-screens', path: null, name: 'x', inherited: false }).label.length, 26)
})

test('the room confirm names up to three agents, then how many more', () => {
  assert.equal(roomConfirm('kith', ['Ada', 'Remy']).title, 'Switch the room to kith?')
  assert.equal(roomConfirm(null, []).title, "Switch the room to each agent's folder?")
  assert.equal(roomConfirm('kith', ['Ada', 'Remy', 'Sol']).message, 'Ada, Remy and Sol start fresh sessions there. The messages stay; anything running stops.')
  assert.ok(roomConfirm('kith', ['Ada', 'Remy', 'Sol', 'Ivy', 'Max']).message.startsWith('Ada, Remy, Sol and 2 more start'))
  assert.ok(roomConfirm('kith', []).message.startsWith('The agents here start'))
})

test('the room sheet lists recently used projects first', () => {
  const p = (id: string) => ({ id, path: `/h/${id}`, paths: [], parent: null, exists: true })
  const recent = [{ path: '/h/x', name: 'x', project: null }, { path: '/h/c', name: 'c', project: 'c' }, { path: '/h/a', name: 'a', project: 'a' }]
  assert.deepEqual(roomProjectsOrder([p('a'), p('b'), p('c'), p('d')], recent).map((x) => x.id), ['c', 'a', 'b', 'd'])
})

test('the room folder comes from the group project: none is each agent\'s folder, an unknown or folderless project is missing', () => {
  const projects = [
    { id: 'kith', path: '/h/kith', paths: [], parent: null, exists: true },
    { id: 'moved', path: '/h/moved', paths: [], parent: null, exists: false },
  ]
  assert.deepEqual(roomFolderOf(null, projects), { kind: 'workspace', path: null, name: 'Each agent\'s folder', inherited: true })
  assert.deepEqual(roomFolderOf('kith', projects), { kind: 'project', project: 'kith', path: '/h/kith', name: 'kith', inherited: false })
  assert.equal(roomFolderOf('gone', projects).missing, true)
  assert.equal(roomFolderOf('moved', projects).missing, true)
  // Before the projects load the pick shows plain, not as missing.
  assert.equal(roomFolderOf('kith', null).missing, undefined)
  assert.equal(roomChipOf(roomFolderOf('gone', projects)).tone, 'attention')
})

test('the room project note says who can use the project, by whether people are seated', () => {
  assert.equal(roomProjectNote(false), 'Every agent here works in it, and any you add later.')
  assert.equal(roomProjectNote(true), 'Every agent here works in it. People in the group can use it too, here and in 1:1 chats with your agents, while in the group.')
})

test('the room joining note names the project when the room has one', () => {
  assert.equal(roomJoiningNote(null), "People see only what's said after joining. Every card comes to you.")
  assert.equal(roomJoiningNote('Run club'), "People see only what's said after joining, and can use Run club with your agents. Every card comes to you.")
})
