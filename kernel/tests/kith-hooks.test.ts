// kith-hooks.test — the Claude Code plugin (adapters/claude-code/hooks/register.tsx), driven with a fake engine:
//   a helper's report is never replaced (SubagentStop never blocks; a stale session file gets a stub written from the
//   helper's last message), mcp__kith__invoke returns the report (also from a helper that runs past the hook's time
//   budget, and says what failed when the hook does), a helper in the owner's session registers with its own
//   permissions and one in a guest's does not, every helper checks MCP tools against its own grants, and only the owner's
//   own run is told the account's email.
//
//   bun test kernel/tests/kith-hooks.test.ts
import { expect, test } from 'bun:test'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { register } from '../adapters/claude-code/hooks/register.tsx'

type Handler = (...args: any[]) => any

import { statSync } from 'node:fs'
const await_stat = (p: string) => statSync(p).mtimeMs
// What a tool.call hook is handed as `next`: invoke reads only its signal.
const nextOf = (signal: AbortSignal = new AbortController().signal) => ({ signal }) as any

function setup(env: Record<string, string> = {}, extra?: (argv: string[]) => { exitCode: number; stdout: string; stderr: string } | undefined, options?: (kernel: string) => Record<string, unknown>, before?: (root: string) => void) {
  const root = mkdtempSync(join(tmpdir(), 'kith-hooks-'))
  const kernel = join(root, 'kernel')
  const agents = join(root, 'agents')
  const state = join(root, 'state')
  mkdirSync(join(kernel, 'bin'), { recursive: true })
  mkdirSync(join(agents, 'builder/role'), { recursive: true })
  mkdirSync(state, { recursive: true })
  writeFileSync(join(kernel, 'bin/kith-pkg'), '')
  writeFileSync(join(kernel, 'PROTOCOL.md'), 'protocol')
  writeFileSync(join(agents, 'builder/role/agent.md'), '---\nname: builder\ndescription: builds\n---\nYou build.\n')
  before?.(root)
  const handlers: Record<string, Handler[]> = {}
  const on = (name: string, ...rest: any[]) => {
    const fn = rest[rest.length - 1] as Handler
    ;(handlers[name] ??= []).push(fn)
    return { catch: (c: Handler) => { (fn as any).onError = c; return undefined } }
  }
  const registered: any[] = []
  const live = new Map<string, any>()   // the agent types the engine holds: registering replaces, dispose drops
  let command: any
  let tool: any
  const calls: string[][] = []
  let nextId = 0
  const $ = {
    env: { get: async (k: string) => (k === 'HOME' ? root : env[k]) },
    fs: {
      exists: async (p: string) => existsSync(p),
      read: async (p: string) => readFileSync(p, 'utf8'),
      write: async (p: string, t: string) => { mkdirSync(join(p, '..'), { recursive: true }); writeFileSync(p, t) },
      list: async (p: string) =>
        (await import('node:fs')).readdirSync(p).map((name) => ({ name, mtimeMs: (await_stat(join(p, name))) })),
      stat: async (p: string) => ({ mtimeMs: (await import('node:fs')).statSync(p).mtimeMs }),
    },
    process: {
      run: async (argv: string[]) => {
        // invoke's wait: a real, short pause so timers (a helper finishing) run between its polls
        if (argv[0] === '/bin/sleep') { await new Promise((r) => setTimeout(r, 5)); return { exitCode: 0, stdout: '', stderr: '' } }
        const j = argv.join(' ')
        calls.push(argv)
        const x = extra?.(argv)
        if (x) return x
        const ok = (stdout: string) => ({ exitCode: 0, stdout, stderr: '' })
        if (j.includes('kith_paths.py'))
          return ok(JSON.stringify({ KITH_STATE: state, KITH_AGENTS: agents, KITH_STATE_REAL: state, KITH_AGENTS_REAL: agents }))
        if (j.includes('kith-pkg list')) return ok(JSON.stringify({ builder: { dir: join(agents, 'builder/role') } }))
        if (j.includes('kith-pkg resolve')) return ok('{}')
        if (j.includes('permission_mode')) return ok('manual\n')
        if (j.includes('project-id')) return ok('kith\n')
        if (j.includes('kith-auth may ')) return ok('member\n')   // shared, unless the test's extra says otherwise
        return { exitCode: 1, stdout: '', stderr: '' }
      },
    },
    agent: {
      register: async (spec: any) => {
        registered.push(spec)
        live.set(spec.name, spec)
        return { agent: `kith:${spec.name}`, dispose: async () => { live.delete(spec.name) } }
      },
      spawn: async () => ({ agentId: `agent-${++nextId}`, model: 'x' }),
    },
    command: { register: async (spec: any) => { command = spec } },
    tool: { register: async (spec: any) => { tool = spec } },
    ui: { toast: () => {} },
    session: { cwd: async () => root },
  }
  register(on as any, (options ? options(kernel) : { kith_path: kernel, invoke_poll_min_ms: 0 }) as any)
  const fire = async (name: string, e: any) => {
    const list = handlers[name] ?? []
    const next = async (x: any) => x
    return list[0]($, e, next)
  }
  return { root, agents, state, $, registered, live, handlers, fire, calls, tool: () => tool, command: () => command }
}

test('SubagentStop never blocks and writes a stub when the session file is stale', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  await t.fire('agent.spawn', { subagentType: 'kith:builder', prompt: 'do the thing', cwd: t.root })
  const spawn = t.handlers['agent.spawn'][0]
  const started = await spawn(t.$, { subagentType: 'kith:builder', prompt: 'do the thing', cwd: t.root }, async (x: any) => ({ agentId: 'a1', prompt: x.prompt }))
  expect(started.prompt).toContain('Before your final report, write')
  const out = await t.fire('classic.SubagentStop', { agent_id: 'a1', last_assistant_message: 'Report: all done', stop_hook_active: false })
  expect(out.block).toBeUndefined()
  const file = join(t.agents, 'builder/memory/sessions/kith.md')
  expect(readFileSync(file, 'utf8')).toContain('Report: all done')
})

test('SubagentStop leaves a session file the helper wrote', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const spawn = t.handlers['agent.spawn'][0]
  await spawn(t.$, { subagentType: 'kith:builder', prompt: 'x', cwd: t.root }, async () => ({ agentId: 'a2' }))
  const file = join(t.agents, 'builder/memory/sessions/kith.md')
  mkdirSync(join(file, '..'), { recursive: true })
  writeFileSync(file, 'mine')
  utimesSync(file, new Date(Date.now() + 5000), new Date(Date.now() + 5000))
  const out = await t.fire('classic.SubagentStop', { agent_id: 'a2', last_assistant_message: 'done' })
  expect(out.block).toBeUndefined()
  expect(readFileSync(file, 'utf8')).toBe('mine')
})

test('a session file of another project written during the run counts: no stub', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const spawn = t.handlers['agent.spawn'][0]
  await spawn(t.$, { subagentType: 'kith:builder', prompt: 'x', cwd: t.root }, async () => ({ agentId: 'a3' }))
  const other = join(t.agents, 'builder/memory/sessions/renamed.md')
  mkdirSync(join(other, '..'), { recursive: true })
  writeFileSync(other, 'mine')
  utimesSync(other, new Date(Date.now() + 5000), new Date(Date.now() + 5000))   // coarse mtimes on CI
  await t.fire('classic.SubagentStop', { agent_id: 'a3', last_assistant_message: 'done' })
  expect(existsSync(join(t.agents, 'builder/memory/sessions/kith.md'))).toBe(false)
})

test('mcp__kith__invoke waits for the helper and returns its report', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const invoke = t.handlers['tool.call'][0]
  const pending = invoke(t.$, { agent: 'builder', task: 'go' }, nextOf())
  await new Promise((r) => setTimeout(r, 20))
  await t.fire('turn.complete', { agentId: 'agent-1', answer: 'the report' })
  expect((await pending).result).toBe('the report')
  // a report that came before the call looked for it
  t.$.agent.spawn = async () => ({ agentId: 'early' }) as any
  await t.fire('turn.complete', { agentId: 'early', answer: 'first' })
  expect((await invoke(t.$, { agent: 'builder', task: 'again' }, nextOf())).result).toBe('first')
})

test('a helper in the owner session has its own permissions; in a guest session it does not', async () => {
  const owner = setup()
  await owner.fire('session.start', { cwd: owner.root })
  const spec = owner.registered[0]
  expect(spec.permissionMode).toBe('default')   // the agent's `manual`
  const cmd: string = spec.hooks.PreToolUse[0].hooks[0].command
  expect(cmd).toContain('kith-helper-allow')
  expect(cmd).toContain(join(owner.agents, 'builder'))
  expect(cmd).toContain(join(owner.agents, 'builder/role/skills/learned'))

  const guest = setup({ KITH_PERSON: 'guest' })
  await guest.fire('session.start', { cwd: guest.root })
  expect(guest.registered[0].permissionMode).toBeUndefined()
  expect(guest.registered[0].hooks.PreToolUse.map((h: any) => h.matcher)).toEqual(['mcp__.*'])
})

// The caller's MCP servers are the helper's too: its own grants decide (kith-auth helper-mcp), asked in the owner's session.
test('every helper checks MCP tools against its own grants: ask for the owner, deny for anyone else', async () => {
  const gate = (t: ReturnType<typeof setup>) => {
    const h = t.registered[0].hooks.PreToolUse.find((x: any) => x.matcher === 'mcp__.*')
    return h.hooks[0].command as string
  }
  const owner = setup()
  await owner.fire('session.start', { cwd: owner.root })
  expect(gate(owner)).toBe(`'${join(owner.root, 'kernel')}/bin/kith-auth' helper-mcp 'builder' ask`)
  const guest = setup({ KITH_PERSON: 'mia', KITH_OWNER: '0' })
  await guest.fire('session.start', { cwd: guest.root })
  expect(gate(guest)).toEndWith(` helper-mcp 'builder' deny`)
  const bad = setup({ KITH_PERSON: '../x', KITH_OWNER: '0' })
  await bad.fire('session.start', { cwd: bad.root })
  expect(bad.registered).toHaveLength(0)   // no valid id: nothing is named at all
})

test('KITH_OWNER decides: an owner run whose KITH_PERSON names the owner still gets the helper permissions', async () => {
  const owner = setup({ KITH_PERSON: 'kai', KITH_OWNER: '1' })
  await owner.fire('session.start', { cwd: owner.root })
  expect(owner.registered[0].permissionMode).toBe('default')
  const guest = setup({ KITH_PERSON: 'guest', KITH_OWNER: '0' })
  await guest.fire('session.start', { cwd: guest.root })
  expect(guest.registered[0].permissionMode).toBeUndefined()
  expect(guest.registered[0].hooks.PreToolUse).toHaveLength(1)
})

// Claude Code gives a hook 10 s of its own time (HookBudget): the clock stops only while a `$` call is in flight, so a
// wait that is no `$` call counts. This meters the same way (wall time minus time inside process.run and agent.spawn)
// and runs a helper that outlasts the budget three times over.
test('mcp__kith__invoke waits for a helper that takes longer than the hook budget, in $ calls only', async () => {
  const BUDGET_MS = 150
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  let inFlight = 0
  const metered = <A extends any[], R>(f: (...a: A) => Promise<R>) => async (...a: A) => {
    const from = Date.now()
    try { return await f(...a) } finally { inFlight += Date.now() - from }
  }
  const $ = { ...t.$, process: { run: metered(t.$.process.run) }, agent: { ...t.$.agent, spawn: metered(t.$.agent.spawn) } }
  const from = Date.now()
  setTimeout(() => void t.fire('turn.complete', { agentId: 'agent-1', answer: 'late report' }), BUDGET_MS * 3)
  const out = await t.handlers['tool.call'][0]($, { agent: 'builder', task: 'go' }, nextOf())
  const total = Date.now() - from
  expect(out.result).toBe('late report')
  expect(total).toBeGreaterThan(BUDGET_MS * 2)
  expect(total - inFlight).toBeLessThan(BUDGET_MS)
})

test('mcp__kith__invoke stops waiting when the call is interrupted, and the helper is left running', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const stop = new AbortController()
  const pending = t.handlers['tool.call'][0](t.$, { agent: 'builder', task: 'go' }, nextOf(stop.signal))
  await new Promise((r) => setTimeout(r, 20))
  stop.abort()
  expect((await pending).result).toContain('interrupted')
})

test('mcp__kith__invoke says why when the hook fails, not just that it did', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const failed = (t.handlers['tool.call'][0] as any).onError
  const timeout = failed(t.$, {}, { error: { kind: 'timeout', message: 'spawn refused', budget: 1000 }, called: false })
  expect(timeout.result).toContain('timeout')
  expect(timeout.result).toContain('spawn refused')
  const threw = failed(t.$, {}, { error: { kind: 'throw', budget: 1000 }, called: false })
  expect(threw.result).toContain('throw')
  expect(threw.result).not.toContain('undefined')
})

// A helper whose turn.complete and SubagentStop never reach the hook must not hold the caller for good.
test('mcp__kith__invoke stops waiting at its cap and says the helper is still running, with its id', async () => {
  const t = setup({}, undefined, (kernel) => ({ kith_path: kernel, invoke_wait_ms: 60, invoke_poll_min_ms: 0 }))
  await t.fire('session.start', { cwd: t.root })
  const from = Date.now()
  const out = await t.handlers['tool.call'][0](t.$, { agent: 'builder', task: 'go' }, nextOf())
  expect(out.result).toContain('still running')
  expect(out.result).toContain('agent-1')
  expect(Date.now() - from).toBeLessThan(2000)
})

test('mcp__kith__invoke counts a sleep that returns at once as a failure, not a wait', async () => {
  // the default floor (500 ms) against the harness's 5 ms sleeps: nothing waited, so the wait ends instead of spinning
  const t = setup({}, undefined, (kernel) => ({ kith_path: kernel }))
  await t.fire('session.start', { cwd: t.root })
  const out = await t.handlers['tool.call'][0](t.$, { agent: 'builder', task: 'go' }, nextOf())
  expect(out.result).toContain('could not wait')
  expect(out.result).toContain('agent-1')
  const failed = setup({}, undefined, (kernel) => ({ kith_path: kernel, invoke_poll_min_ms: 0 }))
  failed.$.process.run = (async () => ({ exitCode: 1, stdout: '', stderr: 'sleep: no' })) as any
  await failed.fire('session.start', { cwd: failed.root })
  expect((await failed.handlers['tool.call'][0](failed.$, { agent: 'builder', task: 'go' }, nextOf())).result).toContain('could not wait')
})

test('mcp__kith__invoke returns at SubagentStop when no turn.complete came', async () => {
  const t = setup()
  await t.fire('session.start', { cwd: t.root })
  const pending = t.handlers['tool.call'][0](t.$, { agent: 'builder', task: 'go' }, nextOf())
  await new Promise((r) => setTimeout(r, 20))
  await t.fire('classic.SubagentStop', { agent_id: 'agent-1', last_assistant_message: 'stopped report' })
  expect((await pending).result).toBe('stopped report')
})

test('kith-helper-allow allows writes under its folders only, symlinks and .. resolved', () => {
  const root = mkdtempSync(join(tmpdir(), 'kith-allow-'))
  mkdirSync(join(root, 'life/memory'), { recursive: true })
  mkdirSync(join(root, 'other'), { recursive: true })
  symlinkSync(join(root, 'life'), join(root, 'link'))
  const run = (file: string) =>
    Bun.spawnSync(['python3', join(import.meta.dir, '../bin/kith-helper-allow'), join(root, 'life')], {
      stdin: new TextEncoder().encode(JSON.stringify({ tool_name: 'Write', tool_input: { file_path: file } })),
    }).stdout.toString()
  expect(run(join(root, 'life/memory/sessions/x.md'))).toContain('"allow"')
  expect(run(join(root, 'link/memory/x.md'))).toContain('"allow"')
  expect(run(join(root, 'life/../other/x.md'))).toBe('')
  expect(run(join(root, 'other/x.md'))).toBe('')
  expect(run('relative.md')).toBe('')
})

// Helper memory follows the run's person (R6): a helper spawned in a guest's run never gets the owner's memory.
const withFacets = (resolve: object | null, facets: string | null) => (argv: string[]) => {
  const j = argv.join(' ')
  if (j.includes('kith-auth') && j.includes(' may ')) return { exitCode: 0, stdout: '', stderr: '' }
  if (j.includes('kith-auth') && j.includes('resolve'))
    return resolve ? { exitCode: 0, stdout: JSON.stringify(resolve), stderr: '' } : { exitCode: 1, stdout: '', stderr: 'no' }
  if (j.includes('kith_facets.py'))
    return facets !== null ? { exitCode: 0, stdout: JSON.stringify({ block: facets, attrs: '' }), stderr: '' } : { exitCode: 1, stdout: '', stderr: 'bad' }
  return undefined
}

async function spawnHelper(t: ReturnType<typeof setup>) {
  writeFileSync(join(t.agents, 'builder/role/agent.md'),
    '---\nname: builder\ndescription: builds\n---\nmem={{MEMORY_DIR}} shared={{SHARED_MEMORY}} files={{FILES_DIR}} who={{PERSON_FILE}}\n')
  mkdirSync(join(t.agents, 'builder/memory/sessions'), { recursive: true })
  writeFileSync(join(t.agents, 'builder/memory/MEMORY.md'), 'OWNER-SECRET')
  writeFileSync(join(t.agents, 'builder/memory/sessions/kith.md'), 'OWNER-SESSION')
  await t.fire('session.start', { cwd: t.root })
  const spawn = t.handlers['agent.spawn'][0]
  return spawn(t.$, { subagentType: 'kith:builder', prompt: 'do the thing', cwd: t.root }, async (x: any) => ({ agentId: 'a1', prompt: x.prompt }))
}

test('owner helper gets the owner load: memory and start files, as bin/kith', async () => {
  const t = setup({}, withFacets(null, '<long-term-memory>OWNER-LOAD</long-term-memory>'))
  const started = await spawnHelper(t)
  expect(started.prompt).toContain('OWNER-LOAD')
  expect(started.prompt).toContain(join(t.agents, 'builder/memory/sessions/kith.md'))
  const f = t.calls.find((c) => c.join(' ').includes('kith_facets'))!
  expect(f[f.indexOf('--kind') + 1]).toBe('owner')
  expect(f[f.indexOf('--project') + 1]).toBe('kith')
  expect(f[f.indexOf('--person-file') + 1]).toBe(join(t.state, 'user.md'))
})

test('owner helper falls back to its MEMORY.md when the load fails', async () => {
  const t = setup({}, withFacets(null, null))
  const started = await spawnHelper(t)
  expect(started.prompt).toContain('OWNER-SECRET')
})

test('a person helper gets the person memory and none of the owner\'s', async () => {
  const t = setup({ KITH_PERSON: 'mia', KITH_OWNER: '0', KITH_PROJECT: 'kith' },
    withFacets({ allowed: 1, owner: 0, person: 'mia', rooms: ['r1'] }, '<memory>MIA-NOTES</memory>'))
  const started = await spawnHelper(t)
  expect(started.prompt).toContain('MIA-NOTES')
  expect(started.prompt).not.toContain('OWNER-SECRET')
  expect(started.prompt).not.toContain(join(t.agents, 'builder/memory/sessions'))
  expect(started.prompt).toContain(join(t.agents, 'builder/memory/people/mia/sessions/kith.md'))
  const f = t.calls.find((c) => c.join(' ').includes('kith_facets'))!
  expect(f[f.indexOf('--kind') + 1]).toBe('person')
  expect(f[f.indexOf('--person') + 1]).toBe('mia')
  expect(f).toContain('--json')
  expect(f[f.indexOf('--person-file') + 1]).toBe(join(t.state, 'people/mia.md'))
  // the stub lands in the person's sessions dir, never the owner's
  await t.fire('classic.SubagentStop', { agent_id: 'a1', last_assistant_message: 'Report: mia done' })
  expect(readFileSync(join(t.agents, 'builder/memory/people/mia/sessions/kith.md'), 'utf8')).toContain('mia done')
  expect(readFileSync(join(t.agents, 'builder/memory/sessions/kith.md'), 'utf8')).toBe('OWNER-SESSION')
})

test('a person helper gets only the run\'s own project, never one named in the prompt or found from the folder', async () => {
  const cases: [string | undefined, string, string][] = [
    // KITH_PROJECT of the run, the name in the prompt, the helper's project
    ['site', 'shop', ''], [undefined, 'shop', ''], ['site', 'site', 'site'], ['site', '', 'site'], [undefined, '', ''],
  ]
  for (const [own, named, want] of cases) {
    for (const person of ['mia', 'bot-ab12', '../x']) {
      const t = setup({ KITH_PERSON: person, KITH_OWNER: '0', ...(own ? { KITH_PROJECT: own } : {}) },
        withFacets({ allowed: 1, owner: 0, person, rooms: [] }, 'NOTES'))
      await t.fire('session.start', { cwd: t.root })
      const spawn = t.handlers['agent.spawn'][0]
      const prompt = (named ? `<kith project="${named}"/>\n` : '') + 'do the thing'
      const started = await spawn(t.$, { subagentType: 'kith:builder', prompt, cwd: t.root }, async (x: any) => ({ agentId: 'a1', prompt: x.prompt }))
      expect(started.prompt).toContain(`<session project="${want || 'none'}"`)
      expect(started.prompt).not.toContain('<kith project')
      for (const f of t.calls.filter((c) => c.join(' ').includes('kith_facets'))) expect(f[f.indexOf('--project') + 1]).toBe(want)
      await t.fire('classic.SubagentStop', { agent_id: 'a1', last_assistant_message: 'done' })
      // the folder is never asked, at spawn or at stop
      expect(t.calls.some((c) => c[0].endsWith('/bin/project-id') && !c[1]?.startsWith('--'))).toBe(false)
    }
  }
})

test('the owner\'s helper still takes a named project, else the folder\'s', async () => {
  for (const [named, want] of [['shop', 'shop'], ['', 'kith']]) {
    const t = setup({ KITH_PROJECT: 'site' }, withFacets(null, 'X'))
    await t.fire('session.start', { cwd: t.root })
    const spawn = t.handlers['agent.spawn'][0]
    const prompt = (named ? `<kith project="${named}"/>\n` : '') + 'do the thing'
    const started = await spawn(t.$, { subagentType: 'kith:builder', prompt, cwd: t.root }, async (x: any) => ({ agentId: 'a1', prompt: x.prompt }))
    expect(started.prompt).toContain(`<session project="${want}"`)
  }
})

test('a bot guest helper is loaded as a guest', async () => {
  const t = setup({ KITH_PERSON: 'bot-ab12', KITH_OWNER: '0' },
    withFacets({ allowed: 1, owner: 0, person: 'bot-ab12', rooms: [] }, 'BOT-NOTES'))
  const started = await spawnHelper(t)
  expect(started.prompt).toContain('BOT-NOTES')
  expect(started.prompt).not.toContain('OWNER-SECRET')
  const f = t.calls.find((c) => c.join(' ').includes('kith_facets'))!
  expect(f[f.indexOf('--kind') + 1]).toBe('guest')
})

test('kith-auth or facets failing gives no memory, never the owner\'s', async () => {
  for (const extra of [withFacets(null, 'X'), withFacets({ allowed: 1, owner: 0, person: 'mia', rooms: [] }, null),
                       withFacets({ allowed: 0, owner: 0, person: 'mia', rooms: [] }, 'X')]) {
    const t = setup({ KITH_PERSON: 'mia', KITH_OWNER: '0' }, extra)
    const started = await spawnHelper(t)
    expect(started.prompt).not.toContain('OWNER-SECRET')
    expect(started.prompt).not.toContain('long-term-memory')
    expect(started.prompt).toContain('do the thing')
  }
  const bad = setup({ KITH_PERSON: '../x', KITH_OWNER: '0' }, withFacets(null, 'X'))
  const started = await spawnHelper(bad)
  expect(started.prompt).not.toContain('OWNER-SECRET')
  expect(started.prompt).not.toContain('Before your final report')
})

test('the memory placeholders are filled for the owner and for a person', async () => {
  const o = setup()
  await spawnHelper(o)
  const life = join(o.agents, 'builder')
  expect(o.registered[0].prompt).toContain(`mem=${life}/memory shared=${life}/memory/shared files=${life}/files who=${o.state}/user.md`)
  const p = setup({ KITH_PERSON: 'mia', KITH_OWNER: '0' })
  await spawnHelper(p)
  const pl = join(p.agents, 'builder')
  const prompt = p.registered[p.registered.length - 1].prompt as string
  expect(prompt).toContain(`mem=${pl}/memory/people/mia shared=${pl}/memory/shared files=${pl}/files/people/mia who=${p.state}/people/mia.md`)
  expect(prompt).not.toContain('{{')
})

// Which kernel the plugin runs when kith_path is empty: KITH_KERNEL, else the installed CLI's stable path; the old
// addresses only on a Mac with no installed CLI at all.
const pkgCalls = (t: { calls: string[][] }) => new Set(t.calls.flat().filter((c) => c?.endsWith('/lib/kith_paths.py')).map((c) => c.replace('/lib/kith_paths.py', '/bin/kith-pkg')))
const touchPkg = (dir: string) => { mkdirSync(join(dir, 'bin'), { recursive: true }); writeFileSync(join(dir, 'bin/kith-pkg'), ''); writeFileSync(join(dir, 'PROTOCOL.md'), 'protocol') }

test('kith_path empty, no installed CLI: the old ~/kith/kernel is the kernel', async () => {
  const t = setup({}, undefined, () => ({}), (root) => touchPkg(join(root, 'kith/kernel')))
  await spawnHelper(t)
  expect(pkgCalls(t)).toEqual(new Set([join(t.root, 'kith/kernel/bin/kith-pkg')]))
})

test('kith_path empty, a CLI installed: cli/current wins over a checkout at ~/kith/kernel', async () => {
  const t = setup({}, undefined, () => ({}), (root) => { touchPkg(join(root, 'kith/kernel')); touchPkg(join(root, '.kith/cli/current/share/kith/kernel')) })
  await spawnHelper(t)
  expect(pkgCalls(t)).toEqual(new Set([join(t.root, '.kith/cli/current/share/kith/kernel/bin/kith-pkg')]))
})

test('KITH_KERNEL beats everything', async () => {
  const t = setup({ KITH_KERNEL: '/dev/checkout/kernel' }, undefined, () => ({}), (root) => touchPkg(join(root, '.kith/cli/current/share/kith/kernel')))
  await spawnHelper(t)
  expect(pkgCalls(t)).toEqual(new Set(['/dev/checkout/kernel/bin/kith-pkg']))
})

// A run for anyone but the owner hears only of the agents shared with that person: the question agent.spawn asks.
const INSTALLED = ['builder', 'diary', 'ledger']
const three = (shared: () => string[], may?: (name: string) => { exitCode: number; stdout: string; stderr: string }) =>
  (env: Record<string, string> = { KITH_PERSON: 'mia', KITH_OWNER: '0', KITH_AGENT: 'front' }) => {
    let root = ''
    const t = setup(env, (argv) => {
      const j = argv.join(' ')
      if (j.includes('kith-pkg list'))
        return { exitCode: 0, stdout: JSON.stringify(Object.fromEntries(INSTALLED.map((n) => [n, { dir: join(root, 'agents', n, 'role') }]))), stderr: '' }
      if (argv[0].endsWith('/bin/kith-auth') && argv[1] === 'may') {
        if (may) return may(argv[3])
        const yes = shared().includes(argv[3])
        return { exitCode: yes ? 0 : 1, stdout: yes ? 'member\n' : `${argv[2]} may not use ${argv[3]}\n`, stderr: '' }
      }
      return undefined
    }, undefined, (r) => {
      root = r
      for (const n of INSTALLED) {
        mkdirSync(join(r, 'agents', n, 'role'), { recursive: true })
        writeFileSync(join(r, 'agents', n, 'role/agent.md'), `---\nname: ${n}\ndescription: keeps the ${n}\n---\nYou.\n`)
      }
    })
    return t
  }

const kithCommand = async (t: ReturnType<typeof setup>, args: string) => {
  const out = await t.handlers['command.run'][0](t.$, { args })
  return (out.text ?? out.context.join('\n')) as string
}
const invoke = async (t: ReturnType<typeof setup>, agent: string) =>
  (await t.handlers['tool.call'][0](t.$, { agent, task: 'go' }, nextOf())).result as string
const spawnDeny = async (t: ReturnType<typeof setup>, agent: string) =>
  (await t.handlers['agent.spawn'][0](t.$, { subagentType: `kith:${agent}`, prompt: 'x', cwd: t.root }, async () => ({ agentId: 'a1' }))).deny as string

test('a guest hears of the one agent shared with them out of three, and of no other', async () => {
  const t = three(() => ['diary'])()
  await t.fire('session.start', { cwd: t.root })
  expect([...t.live.keys()]).toEqual(['diary'])
  expect(t.registered.map((s) => s.name)).toEqual(['diary'])
  const may = t.calls.find((c) => c[1] === 'may')!
  expect(may.slice(1)).toEqual(['may', 'mia', 'builder', '--via', 'front'])
  const list = await kithCommand(t, '')
  expect(list).toContain('kith agents: diary\n')
  const said = JSON.stringify([list, t.tool(), t.command()])
  for (const hidden of ['builder', 'ledger', 'branding']) expect(said).not.toContain(hidden)
})

test('an agent not shared gets the same answer as one that does not exist, everywhere', async () => {
  const t = three(() => ['diary'])()
  await t.fire('session.start', { cwd: t.root })
  for (const ask of [(n: string) => kithCommand(t, `${n} do it`), (n: string) => invoke(t, n), (n: string) => spawnDeny(t, n)]) {
    const real = await ask('ledger')
    expect(real).toBe((await ask('nothing')).replaceAll('nothing', 'ledger'))
    expect(real).toContain('ledger')   // only what the caller typed
    expect(real).not.toContain('builder')
    expect(real).not.toContain('give them')
  }
})

test('a guest with nothing shared: nothing is named, and invoke still answers', async () => {
  const t = three(() => [])()
  await t.fire('session.start', { cwd: t.root })
  expect(t.live.size).toBe(0)
  expect(await kithCommand(t, '')).toContain('kith agents: none\n')
  expect(await kithCommand(t, 'ledger x')).toBe("kith: no agent 'ledger'. Agents: none")
  expect(await invoke(t, 'ledger')).toContain("no agent 'ledger'")
})

test('no answer from kith-auth names no agent, and the run still starts', async () => {
  for (const may of [
    () => { throw new Error('timed out') },
    () => ({ exitCode: 2, stdout: '', stderr: 'unknown verb' }),
  ]) {
    const t = three(() => INSTALLED, may as any)()
    await t.fire('session.start', { cwd: t.root })
    expect(t.live.size).toBe(0)
    expect(t.tool().name).toBe('invoke')
    expect(await kithCommand(t, '')).toContain('kith agents: none\n')
  }
})

test('a room person, a bot and a run with no valid person id get what may says, else nothing', async () => {
  for (const person of ['room-ab12', 'bot-ab12']) {
    const t = three(() => ['diary'])({ KITH_PERSON: person, KITH_OWNER: '0' })
    await t.fire('session.start', { cwd: t.root })
    expect([...t.live.keys()]).toEqual(['diary'])
    expect(t.calls.find((c) => c[1] === 'may')![2]).toBe(person)
  }
  for (const env of [{ KITH_PERSON: '../x', KITH_OWNER: '0' }, { KITH_PERSON: '', KITH_OWNER: '0' }]) {
    const t = three(() => INSTALLED)(env)
    await t.fire('session.start', { cwd: t.root })
    expect(t.live.size).toBe(0)
    expect(t.calls.some((c) => c[1] === 'may')).toBe(false)
  }
})

test('access taken away or given during the run shows at the next look', async () => {
  let shared = ['diary', 'ledger']
  const t = three(() => shared)()
  await t.fire('session.start', { cwd: t.root })
  expect([...t.live.keys()].sort()).toEqual(['diary', 'ledger'])
  shared = ['ledger']
  await t.fire('session.start', { cwd: t.root })   // resume, clear or compact
  expect([...t.live.keys()]).toEqual(['ledger'])
  shared = ['builder']
  expect(await kithCommand(t, '')).toContain('kith agents: builder\n')
  expect([...t.live.keys()]).toEqual(['builder'])
  shared = ['builder', 'diary']   // allowed on a card: invoke registers it before the spawn
  const pending = invoke(t, 'diary')
  await new Promise((r) => setTimeout(r, 20))
  await t.fire('turn.complete', { agentId: 'agent-1', answer: 'done' })
  expect(await pending).toBe('done')
  expect([...t.live.keys()].sort()).toEqual(['builder', 'diary'])
})

// An engine that keeps every registration until its own dispose: nothing may stay listed by being registered twice.
test('a type is registered once, and taken out whole when access goes or its spec changes', async () => {
  let shared = ['diary']
  const t = three(() => shared)()
  const stack: { name: string; description: string }[] = []
  t.$.agent.register = (async (spec: any) => {
    const mine = { name: spec.name, description: spec.description }
    stack.push(mine)
    return { agent: `kith:${spec.name}`, dispose: async () => { const i = stack.indexOf(mine); if (i >= 0) stack.splice(i, 1) } }
  }) as any
  await t.fire('session.start', { cwd: t.root })
  await kithCommand(t, '')
  await kithCommand(t, '')
  expect(stack.map((s) => s.name)).toEqual(['diary'])
  writeFileSync(join(t.agents, 'diary/role/agent.md'), '---\nname: diary\ndescription: new words\n---\nYou.\n')
  await t.fire('session.start', { cwd: t.root })
  expect(stack).toEqual([{ name: 'diary', description: 'new words' }])
  shared = []
  await kithCommand(t, '')
  expect(stack).toEqual([])
})

test('the owner is told of every agent, with no question asked', async () => {
  const t = three(() => [])({})
  await t.fire('session.start', { cwd: t.root })
  expect([...t.live.keys()].sort()).toEqual(INSTALLED)
  expect(await kithCommand(t, '')).toContain('kith agents: builder, diary, ledger\n')
  expect(await kithCommand(t, 'nothing x')).toBe("kith: no agent 'nothing'. Agents: builder, diary, ledger")
  expect(t.tool().inputSchema.properties.agent.description).toBe('Agent name, e.g. branding')
  expect(t.calls.some((c) => c[1] === 'may')).toBe(false)
})

test('a guest never reads the message of a failure inside invoke', async () => {
  const t = three(() => ['diary'])()
  await t.fire('session.start', { cwd: t.root })
  const failed = (t.handlers['tool.call'][0] as any).onError
  const out = failed(t.$, {}, { error: { kind: 'throw', message: 'available: kith:ledger', budget: 1 }, called: false })
  expect(out.result).toBe('kith: invoke failed inside the kith plugin (throw).')
})

test('the account email is left out of every context but the owner\'s own', async () => {
  const context = { blocks: [{ name: 'claudeMd', text: 'c' }, { name: 'userEmail', text: 'e' }] }
  const names = async (env: Record<string, string>) =>
    (await setup(env).fire('prompt.context', context)).blocks.map((b: { name: string }) => b.name)
  for (const owner of [{}, { KITH_OWNER: '1' }, { KITH_OWNER: '1', KITH_PERSON: 'kai' }])
    expect(await setup(owner).fire('prompt.context', context)).toBe(context)
  for (const other of [
    { KITH_OWNER: '0', KITH_PERSON: 'mia' },
    { KITH_PERSON: 'bot-ab12' },
    { KITH_OWNER: '0', KITH_PERSON: 'Not An Id' },
    { KITH_OWNER: '1', KITH_ROOM_MEMBERS: 'mia' },
  ])
    expect(await names(other as Record<string, string>)).toEqual(['claudeMd'])
})
