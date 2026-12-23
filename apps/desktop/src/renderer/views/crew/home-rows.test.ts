import assert from 'node:assert/strict'
import { test } from 'node:test'
import { feedLine, workLine } from './home-rows.ts'

test('the Feed line names the newest poster and counts the rest', () => {
  assert.equal(feedLine([]), 'Nothing new')
  assert.equal(feedLine(['coder', 'coder']), 'coder posted')
  assert.equal(feedLine(['coder', 'devops', 'coder', 'designer', 'architect']), 'coder and 3 more posted')
})

test('the Work line counts agents at work', () => {
  assert.equal(workLine(0), 'Nothing running')
  assert.equal(workLine(2), '2 working')
})

test('waiting requests take priority over recent activity', () => {
  assert.equal(feedLine([], 2), 'Needs your review')
  assert.equal(feedLine(['Ada'], 1), 'Needs your review')
})
