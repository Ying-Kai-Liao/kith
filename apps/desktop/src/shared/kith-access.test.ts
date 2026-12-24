import assert from 'node:assert/strict'
import { test } from 'node:test'
import { accessHidden, accountText, agentKeys, budgetPeople, groupGrants, guestSites, keyDetail, keyName, parseAllowed, peopleGroups, personTitle, readSite, ruleDetail, ruleText, websitesShown } from './kith-access.ts'
import type { AccessGrant } from './kith-info.ts'
import type { KeyRow } from './secret-card.ts'

const key = (over: Partial<KeyRow>): KeyRow => ({ profile: 'notion/library', service: 'notion', account: 'library', owner: 'kai', vars: ['NOTION_TOKEN'], agents: ['designer'], lastUsed: null, ...over })
const grant = (over: Partial<AccessGrant>): AccessGrant => ({ key: 'k', kind: 'read', agent: 'designer', person: 'mia', name: 'Mia', target: '~/docs', since: null, approvedBy: 'owner', ...over })

test('only the keys this agent holds', () => {
  const rows = [key({}), key({ profile: 'github/work', agents: ['scout'] }), key({ profile: 'x', agents: [] })]
  assert.deepEqual(agentKeys(rows, 'designer').map((k) => k.profile), ['notion/library'])
  assert.deepEqual(agentKeys([], 'designer'), [])
})

test('account and key lines', () => {
  assert.equal(accountText(key({})), 'notion · library')
  assert.equal(keyName(key({ vars: ['A', 'B'] })), 'A, B')
  assert.equal(keyName(key({ vars: [] })), 'library')
  const now = Date.parse('2026-10-29T12:00:00Z')
  assert.equal(keyDetail(key({ lastUsed: '2026-10-29T10:00:00Z' }), now), 'Keychain · last used 2 h ago')
  assert.equal(keyDetail(key({ lastUsed: null }), now), 'Keychain · never used')
  assert.equal(keyDetail(key({ lastUsed: 'nonsense' }), now), 'Keychain · never used')
})

test('grants group by person in first-seen order', () => {
  const groups = groupGrants([grant({ key: '1' }), grant({ key: '2', person: '*', name: '' }), grant({ key: '3', kind: 'domain', target: 'a.org' })])
  assert.deepEqual(groups.map((g) => [g.person, g.grants.map((x) => x.key)]), [['mia', ['1', '3']], ['*', ['2']]])
  assert.equal(personTitle(groups[0]!), 'Mia')
  assert.equal(personTitle(groups[1]!), 'Everyone')
  assert.equal(personTitle({ person: 'p1', name: '' }), 'p1')
})

const budgets = (b: Record<string, number | null>) => ({ agent: 'coder', month: '2026-12', people: {}, budgets: b })
const site = (over: Partial<AccessGrant>) => grant({ kind: 'domain', person: '*', name: '', target: 'example.org', ...over })

test('websites: only the everyone-row domains, which leave People', () => {
  const rows = [site({ key: 's' }), grant({ key: 'own', kind: 'domain', target: 'a.org' }), grant({ key: 'dir', person: '*', name: '' })]
  assert.deepEqual(guestSites(rows).map((g) => g.key), ['s'])
  assert.deepEqual(peopleGroups(rows, null, []).map((g) => [g.person, g.grants.map((x) => x.key)]), [['mia', ['own']], ['*', ['dir']]])
  assert.deepEqual(peopleGroups([site({})], null, []), [])
})

test('a person with only the agent is listed, by the known name', () => {
  const people = budgets({ sam: 20, mia: null, owner: 5 })
  assert.deepEqual(budgetPeople(people), ['sam', 'mia'])
  const groups = peopleGroups([grant({ name: '' })], people, [{ personId: 'sam', name: 'Sam' }, { personId: 'mia', name: 'Mia' }])
  assert.deepEqual(groups.map((g) => [personTitle(g), g.grants.length]), [['Mia', 1], ['Sam', 0]])
  assert.equal(personTitle(peopleGroups([], budgets({ p9: null }), [])[0]!), 'p9')
})

test('websites show for a shared agent or an added site, not for package sites alone', () => {
  const packaged = site({ approvedBy: 'package' })
  assert.equal(websitesShown([], null), false)
  assert.equal(websitesShown([packaged], budgets({})), false)
  assert.equal(websitesShown([packaged], budgets({ sam: null })), true)
  assert.equal(websitesShown([packaged, site({ approvedBy: 'owner' })], null), true)
  assert.equal(websitesShown([site({ approvedBy: null })], null), true)
})

test('a typed host or pasted link reads as one exact host', () => {
  assert.deepEqual(readSite(' Docs.Example.org '), { host: 'docs.example.org', link: false })
  assert.deepEqual(readSite('https://docs.example.org:8443/a?b#c'), { host: 'docs.example.org', link: true })
  assert.deepEqual(readSite('www.example.org/page'), { host: 'www.example.org', link: true })
  assert.deepEqual(readSite('example.org.'), { host: 'example.org', link: false })
  for (const bad of ['', 'example', '*.example.org', 'example.org:443', '10.0.0.1', 'two words.org', 'http://', 'ftp://example.org']) assert.equal(readSite(bad).host, null, bad)
})

test('a 403 or 404 hides the section', () => {
  assert.equal(accessHidden({ status: 403 }), true)
  assert.equal(accessHidden({ status: 404 }), true)
  assert.equal(accessHidden(new Error('unknown method listKeys')), true)
  assert.equal(accessHidden({ status: 500 }), false)
  assert.equal(accessHidden(null), false)
})

test('a sentence rule shows the action, not the boilerplate', () => {
  const sentence = (input: string) => `The owner approved the agent "x" doing exactly this one thing with Bash: ${input}. It is allowed, with that input only; it covers nothing else.`
  assert.equal(ruleText({ kind: 'prose', rule: sentence('{"command": "ls -la /tmp"}') }), 'Bash: ls -la /tmp')
  assert.equal(ruleText({ kind: 'prose', rule: sentence('{"a": 1}') }), 'Bash: {"a": 1}')
  const long = ruleText({ kind: 'prose', rule: sentence(`{"command": "${'z'.repeat(200)}"}`) })
  assert.ok(long.startsWith('Bash: zzz') && long.length === 90)
})

test('allowed rules: rows, a damaged file, short sentences and the detail line', () => {
  const raw = { allowed: [{ id: 'a1b2', rule: 'Bash(ls /tmp)', kind: 'rule', reason: '[Data Exfiltration]', added: '2026-10-29T10:00:00Z' }, { rule: 'no id' }, { id: 'x', rule: '' }, { id: 'p', rule: 'p'.repeat(200), kind: 'prose', reason: 5, added: 'nonsense' }], error: 'allowed.json is not usable' }
  const { rules, error } = parseAllowed(raw)
  assert.deepEqual(rules.map((r) => [r.id, r.kind]), [['a1b2', 'rule'], ['p', 'prose']])
  assert.equal(error, 'allowed.json is not usable')
  assert.deepEqual(parseAllowed(null), { rules: [], error: null })
  assert.deepEqual(parseAllowed({ allowed: [] }), { rules: [], error: null })
  assert.equal(ruleText(rules[0]!), 'Bash(ls /tmp)')
  assert.equal(ruleText(rules[1]!).length, 90)
  assert.ok(ruleText(rules[1]!).endsWith('…'))
  const now = Date.parse('2026-10-29T12:00:00Z')
  assert.equal(ruleDetail(rules[0]!, now), 'Blocked: [Data Exfiltration] · 2 h ago')
  assert.equal(ruleDetail(rules[1]!, now), '')
})
