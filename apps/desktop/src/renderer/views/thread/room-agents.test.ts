import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

test("a room's agents are drawn as the owner has them, and by name when the host sends no picture", async () => {
  const { roomAgentBot, roomAgentBots } = await import('./people/room-agents.ts')
  const { avatarImage } = await import('../../../shared/crew.ts')
  const room = { agents: ['designer', 'helper'], agentList: [{ id: 'b1', name: 'designer' }, { id: 'b2', name: 'helper', avatar: { source: 'spare:heart', color: 'kith:violet', shape: 'blob' } }] }
  assert.deepEqual(roomAgentBots(room).map((b) => [avatarImage(b)!.name, b.avatarColor]), [['designer', ''], ['heart', 'kith:violet']])
  assert.equal(avatarImage(roomAgentBot([room], 'b2', 'helper'))!.name, 'heart')
  assert.equal(avatarImage(roomAgentBot([room], 'gone', 'designer'))!.name, 'designer')
  assert.deepEqual(roomAgentBots({ agents: ['unknown'] }).map((b) => avatarImage(b)!.name), ['builder'])
})
