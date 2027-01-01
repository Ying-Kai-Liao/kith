import assert from 'node:assert/strict'
import { test } from 'node:test'
import { composerEnter, imeKey } from './composer-keyboard.ts'
const enter = { key: 'Enter', shiftKey: false, altKey: false, repeat: false, isComposing: false, keyCode: 13 }

test('Enter sends; Shift/Option-Enter preserve multiline input', () => {
  assert.equal(composerEnter(enter), 'send')
  assert.equal(composerEnter({ ...enter, shiftKey: true }), 'newline')
  assert.equal(composerEnter({ ...enter, altKey: true }), 'newline')
})

test('CJK candidate confirmation and a held Enter never send', () => {
  assert.equal(composerEnter({ ...enter, isComposing: true }), 'ignore')
  assert.equal(composerEnter({ ...enter, keyCode: 229 }), 'ignore')
  assert.equal(composerEnter({ ...enter, repeat: true }), 'ignore')
})

test('a key is the input method\'s while composing, and on the confirming Return in either browser order', () => {
  assert.ok(imeKey(true, { isComposing: false, keyCode: 40 }))
  assert.ok(imeKey(false, { isComposing: true, keyCode: 27 }))
  // Safari: compositionend has already fired, so only the keyCode is left to say it.
  assert.ok(imeKey(false, { isComposing: false, keyCode: 229 }))
  // The next Return is an ordinary one.
  assert.ok(!imeKey(false, { isComposing: false, keyCode: 13 }))
})
