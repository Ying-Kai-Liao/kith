import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isSettingsPage, resolveSettingsPage, SETTINGS_PAGES } from './settings-pages.ts'

test('computers is still a settings page and opens Account', () => {
  assert.equal(isSettingsPage('computers'), true)
  assert.equal(resolveSettingsPage('computers'), 'account')
})

test('every other page resolves to itself', () => {
  for (const page of SETTINGS_PAGES.filter((p) => p !== 'computers' && p !== 'people')) assert.equal(resolveSettingsPage(page), page)
})

test('shared is a settings page of its own, right under Account', () => {
  assert.equal(isSettingsPage('shared'), true)
  assert.equal(resolveSettingsPage('shared'), 'shared')
  assert.equal(SETTINGS_PAGES[SETTINGS_PAGES.indexOf('account') + 1], 'shared')
})
