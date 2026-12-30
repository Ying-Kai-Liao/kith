import assert from 'node:assert/strict'
import { test } from 'node:test'
import { accountName, nameProblem, splitName } from './account-name.ts'

test('an account is named by first and last name, else its username', () => {
  assert.equal(accountName({ first: 'Ada', last: 'Whitlock', username: 'ada' }), 'Ada Whitlock')
  assert.equal(accountName({ first: null, last: ' Whitlock ' }), 'Whitlock')
  assert.equal(accountName({ first: ' ', username: 'ada-w' }), 'ada-w')
  assert.equal(accountName({}), null)
  assert.equal(accountName({ first: 'ada@example.com' }), null)
})

test('one field splits at the first space; a name with none is all first name', () => {
  assert.deepEqual(splitName(' Ada Mary Whitlock '), { first: 'Ada', last: 'Mary Whitlock' })
  assert.deepEqual(splitName('林書瑜'), { first: '林書瑜', last: '' })
})

test('a name is one line without "@"', () => {
  assert.equal(nameProblem('Ines Duarte'), null)
  for (const bad of ['', '  ', 'a@b', 'a\nb', 'a‮b', 'x'.repeat(101), 7]) assert.notEqual(nameProblem(bad), null, String(bad))
})
