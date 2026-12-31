import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canSaveName, editName, fieldValue, nameFooter } from './your-name.ts'

test('the line under the card says what others see', () => {
  assert.equal(nameFooter('Ines'), 'Everyone in your groups sees it next to your messages.')
  assert.equal(nameFooter(null), 'People in your groups see “A guest” until you add it.')
})

test('Save is off until the name has changed and is not empty', () => {
  const edit = editName('Ines')
  assert.equal(canSaveName(edit, 'Ines'), false)
  for (const [draft, on] of [['Ines', false], [' Ines ', false], ['', false], ['   ', false], ['Inês', true]] as const) {
    assert.equal(canSaveName({ ...edit, draft }, 'Ines'), on, JSON.stringify(draft))
  }
  assert.equal(canSaveName(editName(null), null), false)
  assert.equal(canSaveName({ ...editName(null), draft: 'Ada' }, null), true)
})

test('a name changed elsewhere shows in an untouched field and is not overwritten by an unchanged one', () => {
  const edit = editName('Ines')
  assert.equal(fieldValue(edit, 'Inez'), 'Inez')
  assert.equal(canSaveName(edit, 'Inez'), false)
  // Typed back to what the edit started from: still unchanged.
  assert.equal(canSaveName({ ...edit, draft: 'Ines' }, 'Inez'), false)
  // Typed to the name that already arrived: nothing to save.
  assert.equal(canSaveName({ ...edit, draft: 'Inez' }, 'Inez'), false)
  assert.equal(fieldValue({ ...edit, draft: 'Inês' }, 'Inez'), 'Inês')
})
