import assert from 'node:assert/strict'
import { test } from 'node:test'
import { activityPhrase } from './activity-phrase.ts'

test("the host's own generic phrases pass through", () => {
  assert.equal(activityPhrase('Thinking…'), 'Thinking…')
  assert.equal(activityPhrase('Typing…'), 'Typing…')
})

test('tool titles become plain phrases', () => {
  assert.equal(activityPhrase('Read /Users/demo/code/pace/src/pace.js'), 'Reading files…')
  assert.equal(activityPhrase('Grep weeklyTotals'), 'Reading files…')
  assert.equal(activityPhrase('Glob **/*.ts'), 'Reading files…')
  assert.equal(activityPhrase('Edit `src/pace.js`'), 'Editing files…')
  assert.equal(activityPhrase('Write notes.md'), 'Editing files…')
  assert.equal(activityPhrase('WebFetch https://example.com'), 'Looking online…')
  assert.equal(activityPhrase('WebSearch isoWeek'), 'Looking online…')
})

test('a shell command, however long or multi-line, is never shown', () => {
  assert.equal(activityPhrase('cd ~; du -xsk .[!.]* * 2>/dev/null | sort -rn | head -14'), 'Working…')
  assert.equal(activityPhrase('npm test'), 'Working…')
  assert.equal(activityPhrase('Readme.sh --all'), 'Working…')
  assert.equal(activityPhrase('echo a\nRead b'), 'Working…')
})

test('empty or missing is Working…', () => {
  assert.equal(activityPhrase(''), 'Working…')
  assert.equal(activityPhrase('   '), 'Working…')
  assert.equal(activityPhrase(null), 'Working…')
  assert.equal(activityPhrase(undefined), 'Working…')
})
