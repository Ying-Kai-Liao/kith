import type { EngineInterface, Register } from 'claude-code'

// Claude Code adapter for kith. The kernel (bin/, PROTOCOL.md) lives in the kith repo; the installed agents in the
// agents folder (<kith>/agents/<name>/role, each its own git repo, next to the agent's memory, data and files; listed by bin/kith-pkg); this plugin only reads them:
//   session.start      register every installed agent's agent.md as `kith:<name>`, pinned for this session to the
//                      package version bin/kith-pkg resolves (edits made meanwhile apply to the next session); a run for
//                      anyone but the owner registers, lists and names only those its person may use (`kith-auth may`)
//   agent.spawn        resolve the project, prepend it and the agent's memory to the task
//   turn.step          the agent's `effort:` (agent.md frontmatter) on its model requests; `model:` is set at register
//   classic.SubagentStop  if the agent didn't write its session file, write a short stub from its last message (never
//                      blocks: a second turn would replace the helper's report with the answer to the nudge)
//   /kith, mcp__kith__invoke  list agents; call one with an explicit project (invoke waits for the report and returns it, up to 20 min, then says the helper is still running and its id)
// The kernel comes from kith_path (default the installed CLI's, ~/.kith/cli/current/share/kith/kernel); agents and state from the resolver, as every
// kernel tool finds them (lib/kith_paths.py).

type Spawned = { agent: string; project: string; isNamed: boolean; cwd: string; task: string; startedMs: number; sessionsDir?: string }

const spawned = new Map<string, Spawned>()
// A subagent's final report by agent id (turn.complete, else SubagentStop), for mcp__kith__invoke to hand to its caller.
// Bounded to REPORTS_KEPT; a report an invoke is still waiting for is never the one dropped.
const REPORTS_KEPT = 32
const reports = new Map<string, string>()
const waiting = new Set<string>()
function keepReport(id: string, text: string) {
  reports.set(id, text)
  while (reports.size > REPORTS_KEPT) {
    const old = [...reports.keys()].find((k) => !waiting.has(k))
    if (old === undefined) break
    reports.delete(old)
  }
}
// Reasoning effort per kith agent (from agent.md) and per running kith subagent. A spawn has no effort field, so
// agent.spawn notes the agent and turn.step applies it to that agent's requests.
const EFFORTS = new Set(['low', 'medium', 'high', 'xhigh', 'max'])
const agentEffort = new Map<string, string>()
const runningEffort = new Map<string, string>()

function frontmatter(text: string): { fields: Record<string, string>; body: string } {
  const m = /^---\n([\s\S]*?)\n---\n?/.exec(text)
  if (!m) return { fields: {}, body: text }
  const fields: Record<string, string> = {}
  for (const line of m[1].split('\n')) {
    const kv = /^([A-Za-z_-]+):\s*(.*)$/.exec(line)
    if (kv) fields[kv[1]] = kv[2].trim()
  }
  return { fields, body: text.slice(m[0].length) }
}

async function kithRoot($: EngineInterface, configured: unknown): Promise<string> {
  const set = typeof configured === 'string' ? configured.trim() : ''
  const home = (await $.env.get('HOME')) ?? ''
  const override = ((await $.env.get('KITH_KERNEL')) ?? '').trim()   // the developer override, ahead of everything
  if (override) return override.replace(/^~(?=\/)/, home)
  if (set) return set.replace(/^~(?=\/)/, home)
  // The installed CLI's stable path (scripts/install.sh keeps cli/current on the release in use, ~/.hq on a Mac that has not migrated).
  // Never a checkout found by looking around: a developer points kith_path (or KITH_KERNEL) at theirs.
  for (const m of [`${home}/.kith`, `${home}/.hq`]) {
    const k = `${m}/cli/current/share/kith/kernel`
    if (await $.fs.exists(`${k}/bin/kith-pkg`)) return k
  }
  // No installed CLI at all (a Mac that has not moved to the release layout yet): the kernel it has is the only one, so the
  // old addresses are not a silent checkout pick-up. Once cli/current exists they are never looked at.
  for (const k of [`${home}/kith/kernel`, `${home}/hq/kernel`, `${home}/.kith/kernel`, `${home}/.hq/kernel`]) if (await $.fs.exists(`${k}/bin/kith-pkg`)) return k
  return `${home}/.kith/cli/current/share/kith/kernel`
}

// Where things are, from the kernel's one resolver (lib/kith_paths.py): the state folder (~/.kith) and
// agents/, each as an address and with symlinks resolved (_REAL, what permission rules are matched against).
async function kithPaths($: EngineInterface, kith: string): Promise<Record<string, string>> {
  const run = await $.process.run(['/usr/bin/python3', `${kith}/lib/kith_paths.py`, '--json'], { timeoutMs: 10_000 })
  try {
    if (run.exitCode === 0) return JSON.parse(run.stdout) as Record<string, string>
  } catch {}
  return { KITH_STATE: `${kith}/state`, KITH_AGENTS: `${kith}/agents`, KITH_STATE_REAL: `${kith}/state`, KITH_AGENTS_REAL: `${kith}/agents` }
}

// Helpers that take $ must be top-level functions: the hooks loader refuses the whole module otherwise.

// Installed agents, {name: package folder}: the agents folder first, then the repo's own agents/ (older installs).
async function listAgents($: EngineInterface, kith: string): Promise<Record<string, string>> {
  const run = await $.process.run([`${kith}/bin/kith-pkg`, 'list', '--json'], { timeoutMs: 30_000 })
  try {
    const out = run.exitCode === 0 ? (JSON.parse(run.stdout) as Record<string, { dir: string }>) : {}
    return Object.fromEntries(Object.entries(out).map(([name, o]) => [name, o.dir]))
  } catch {
    return {}
  }
}

// One call pins every agent: {name: {dir, version, note}}. Empty when kith-pkg fails; agents then run live.
async function resolvePackages($: EngineInterface, kith: string): Promise<Record<string, { dir: string; note: string }>> {
  const run = await $.process.run([`${kith}/bin/kith-pkg`, 'resolve', '--all', '--json'], { timeoutMs: 30_000 })
  try {
    return run.exitCode === 0 ? (JSON.parse(run.stdout) as Record<string, { dir: string; note: string }>) : {}
  } catch {
    return {}
  }
}

// One line on where this session sits among the user's projects (bin/project-id --info, --children), or '' for a
// project with no parent, home or children. In a repo: its parents and their files. At a parent: what it holds.
// The project is the folder's for the owner; anyone else's run has only its own (KITH_PROJECT).
async function projectContext($: EngineInterface, kith: string, cwd: string): Promise<string> {
  const run = async (...args: string[]) => {
    const r = await $.process.run([`${kith}/bin/project-id`, ...args], { timeoutMs: 10_000 })
    return r.exitCode === 0 ? r.stdout.trim() : null
  }
  const id = (await runPerson($)) === '' ? await run(cwd) : await $.env.get('KITH_PROJECT')
  if (!id) return ''
  const rows = (out: string | null) => (out ? out.split('\n').map((l) => l.split('\t')) : [])
  const chain = rows(await run('--info', id))
  const held = rows(await run('--children', id))
  const homes = chain.filter(([, h]) => h && h !== '-').map(([p, h]) => `${p}: ${h}`)
  if (chain.length < 2 && !homes.length && !held.length) return ''
  const parents = chain.slice(1).map(([p]) => p)
  return (
    `kith project: ${id}` + (parents.length ? `, part of ${parents.join(' → ')}` : '') + '.' +
    (held.length
      ? ` It holds ${held.map(([c, d]) => `${c} (${d === '-' ? 'not on this Mac' : d})`).join(', ')}.`
      : '') +
    (homes.length ? ` The user's own files for it (specs, briefs, contracts): ${homes.join('; ')}.` : '') +
    (parents.length
      ? ' Open the parent\'s files only when the task needs more than this project; `kith project` shows the rest.'
      : ' `kith project` shows the rest.')
  )
}

const q = (v: string) => `'${v.replaceAll("'", `'\\''`)}'`

// Who a run's memory belongs to: '' for the owner (KITH_OWNER decides; KITH_PERSON can name the owner too, and without
// either the run is the owner's), else the person's id. A KITH_PERSON that is no valid id yields null: no memory at all.
async function runPerson($: EngineInterface): Promise<string | null> {
  const flag = await $.env.get('KITH_OWNER')
  const person = (await $.env.get('KITH_PERSON')) ?? ''
  if (flag !== undefined && flag !== '' ? flag === '1' : !person) return ''
  return /^[a-z][a-z0-9-]*$/.test(person) ? person : null
}

// A helper shares its caller's MCP servers, so every helper checks a kith service's tool against its own grant
// (kith-auth helper-mcp): without one, `ask` in the owner's session (a role limit the owner can pass), `deny` in anyone else's.
function mcpGate(kith: string, name: string, decision: 'ask' | 'deny') {
  return { matcher: 'mcp__.*', hooks: [{ type: 'command', command: [q(`${kith}/bin/kith-auth`), 'helper-mcp', q(name), decision].join(' ') }] }
}

// What a helper keeps of its own when it runs in the owner's session: its role's permission mode (as bin/kith picks it:
// KITH_PERMISSION_MODE, the agent's settings, else kith's default), and a PreToolUse that allows writes to `dirs`.
async function ownPermissions($: EngineInterface, kith: string, name: string, dirs: string[]) {
  const mode = await $.process.run(['/usr/bin/python3', `${kith}/lib/kith_settings.py`, 'permission_mode', name], { timeoutMs: 10_000 })
  const raw = mode.exitCode === 0 ? mode.stdout.trim() : ''
  const permissionMode = ({ manual: 'default', dontAsk: 'auto' } as Record<string, string>)[raw] ?? raw
  return {
    ...(permissionMode ? { permissionMode } : {}),
    hooks: {
      PreToolUse: [{
        matcher: 'Write|Edit|MultiEdit|NotebookEdit',
        hooks: [{ type: 'command', command: [q(`${kith}/bin/kith-helper-allow`), ...dirs.map(q)].join(' ') }],
      }, mcpGate(kith, name, 'ask')],
    },
  }
}

type AgentSpecOf = Parameters<EngineInterface['agent']['register']>[0]
type Told = { as: string; dispose: () => Promise<void> }   // a type the engine holds: its spec, and how to take it out

// The one question of whether a run for `person` may use agent `name` as this agent's helper. No answer is no.
async function mayUse($: EngineInterface, kith: string, person: string, name: string): Promise<boolean> {
  try {
    const caller = (await $.env.get('KITH_AGENT')) ?? ''
    const r = await $.process.run([`${kith}/bin/kith-auth`, 'may', person, name, ...(caller ? ['--via', caller] : [])],
      { timeoutMs: 10_000 })
    return r.exitCode === 0
  } catch {
    return false
  }
}

// What a run for anyone but the owner is told about an agent it can't use: the same whether or not there is one.
const notShared = (name: string) =>
  `no agent '${name}' for this run: it may use only what the owner shares with its person, and only the owner can change that.`

// The agent types of a run for anyone but the owner: those `person` may use, and no other (null: no valid person, so
// none). Asked again each time, all at once, so one shared since is added and one taken away is dropped. Returns them.
// A type told as it is stays as it is, and a changed one is taken out first: nothing rests on a second registration
// replacing the first.
async function tellShared($: EngineInterface, kith: string, person: string | null,
                          specs: Map<string, AgentSpecOf>, told: Map<string, Told>): Promise<string[]> {
  const names = [...new Set([...specs.keys(), ...told.keys()])].sort()
  const ok = await Promise.all(names.map(async (n) => !!person && specs.has(n) && (await mayUse($, kith, person, n))))
  for (const [i, name] of names.entries()) {
    const as = ok[i] ? JSON.stringify(specs.get(name)) : ''
    if (told.get(name)?.as === as) continue
    await told.get(name)?.dispose()
    told.delete(name)
    if (ok[i]) told.set(name, { as, dispose: (await $.agent.register(specs.get(name)!)).dispose })
  }
  return names.filter((_, i) => ok[i])
}

export const register: Register = (on, options) => {

  // agentDir: the pinned snapshot from kith-pkg (or the live folder when versioning is unavailable).
  // state: the state folder; stateReal: the same with symlinks resolved ({{HOME_REAL}}, used by permission rules).
  let state = ''
  let stateReal = ''
  let userHome = ''
  let agentsRoot = ''
  let machine = ''
  let installed: Record<string, string> = {}
  let agentsReal = ''
  let projectLine = ''
  // An agent's life (memory, data, files): its folder next to role/; older layouts: <state>/agents/<name>.
  const lifeOf = (agent: string, kith: string, real = false) => {
    const dir = installed[agent]
    if (dir?.endsWith('/role')) return real && agentsReal ? `${agentsReal}/${agent}` : dir.slice(0, -'/role'.length)
    return `${(real && stateReal) || state || kith}/agents/${agent}`
  }
  // The run's memory layout, as bin/kith renders it: the owner's is the agent's memory/ itself; anyone else's is
  // memory/people/<id>/, with their outputs in files/people/<id>/ and who they are in <state>/people/<id>.md.
  // person '' is the owner.
  const layout = (agent: string, kith: string, person: string) => {
    const life = lifeOf(agent, kith)
    return person
      ? { mem: `${life}/memory/people/${person}`, files: `${life}/files/people/${person}`,
          personFile: `${state || kith}/people/${person}.md`, shared: `${life}/memory/shared` }
      : { mem: `${life}/memory`, files: `${life}/files`, personFile: `${state || kith}/user.md`, shared: `${life}/memory/shared` }
  }
  let runWho: string | null = ''
  // A run for anyone but the owner: every agent's type as built at session start, and the ones it has been told of.
  const specs = new Map<string, AgentSpecOf>()
  const told = new Map<string, Told>()
  const fill = (text: string, kith: string, agent: string, agentDir = installed[agent] ?? `${kith}/agents/${agent}`) => {
    const l = layout(agent, kith, runWho ?? '')
    return text
      .replaceAll('{{MEMORY_DIR}}', l.mem)
      .replaceAll('{{SHARED_MEMORY}}', l.shared)
      .replaceAll('{{FILES_DIR}}', l.files)
      .replaceAll('{{PERSON_FILE}}', l.personFile)
      .replaceAll('{{AGENT_DIR}}', agentDir)
      .replaceAll('{{AGENTS}}', agentsRoot || `${state || kith}/packages`)
      .replaceAll('{{PACKAGE}}', installed[agent] ?? `${kith}/agents/${agent}`)
      .replaceAll('{{HOME_DIR}}', lifeOf(agent, kith))
      .replaceAll('{{HOME_REAL}}', lifeOf(agent, kith, true))
      .replaceAll('{{STATE}}', state || kith)
      .replaceAll('{{MACHINE}}', machine || `${userHome}/.kith`)
      .replaceAll('{{USER_HOME}}', userHome)
      .replaceAll('{{KITH}}', kith)
      .replaceAll('{{HQ}}', kith)   // role repos written before the rename
      .replaceAll('{{AGENT}}', agent)
  }

  on('session.start', async ($, e, next) => {
    const result = await next(e)
    const kith = await kithRoot($, (options.kith_path || options.hq_path))
    if (!(await $.fs.exists(`${kith}/bin/kith-pkg`))) {
      $.ui.toast(`kith: no kith repo at ${kith}; set kith_path in /plugin config`)
      return result
    }
    const protocol = await $.fs.read(`${kith}/PROTOCOL.md`)
    const where = await kithPaths($, kith)
    state = where.KITH_STATE
    stateReal = where.KITH_STATE_REAL
    agentsRoot = where.KITH_AGENTS
    machine = where.KITH_MACHINE ?? ''
    agentsReal = where.KITH_AGENTS_REAL
    installed = await listAgents($, kith)
    userHome = (await $.env.get('HOME')) ?? ''
    projectLine = await projectContext($, kith, e.cwd)
    const packages = await resolvePackages($, kith)
    // A subagent inherits the caller's permissions. For the owner's session the helper gets its own role's instead
    // (its permission mode, and its own memory, files and notes writable). A run for anyone else (KITH_PERSON, set by
    // bin/kith) stays capped by the caller: nothing is widened for a guest. Either way its MCP tools go through mcpGate.
    // bin/kith says whether the run is the owner's (KITH_OWNER; KITH_PERSON can name the owner too); without it, no person means owner.
    runWho = await runPerson($)
    const isOwner = runWho === ''
    specs.clear()
    for (const [name, dir] of Object.entries(installed)) {
      const file = `${dir}/agent.md`
      if (!(await $.fs.exists(file))) continue
      const pkg = packages[name]
      // The pinned agent.md, so model and effort change with the version like everything else.
      const pinned = pkg && (await $.fs.exists(`${pkg.dir}/agent.md`)) ? `${pkg.dir}/agent.md` : file
      const { fields, body } = frontmatter(await $.fs.read(pinned))
      if (EFFORTS.has(fields.effort ?? '')) agentEffort.set(name, fields.effort)
      else agentEffort.delete(name)
      const rendered = pkg && (await $.fs.exists(`${pkg.dir}/prompt.md`)) ? await $.fs.read(`${pkg.dir}/prompt.md`) : ''
      const spec: AgentSpecOf = {
        name,
        description: fields.description ?? `kith specialist: ${name}`,
        prompt: rendered
          ? fill(rendered, kith, name, pkg.dir)
          : `${fill(body, kith, name)}\n${fill(protocol, kith, name)}`,
        ...(fields.model ? { model: fields.model } : {}),
        ...(isOwner
          ? await ownPermissions($, kith, name, [
              lifeOf(name, kith), lifeOf(name, kith, true),
              `${dir}/skills/learned`, ...(agentsReal ? [`${agentsReal}/${name}/role/skills/learned`] : []),
              `${state || kith}/projects`, ...(stateReal ? [`${stateReal}/projects`] : []),
            ])
          : { hooks: { PreToolUse: [mcpGate(kith, name, 'deny')] } }),
      }
      if (isOwner) await $.agent.register(spec)
      else specs.set(name, spec)
    }
    if (!isOwner) await tellShared($, kith, runWho, specs, told)
    await $.command.register({
      name: 'kith',
      description: 'kith specialists: list them, or delegate a task (/kith <agent> [-p project] <task>)',
      argumentHint: '[agent] [-p project] [task]',
    })
    await $.tool.register({
      name: 'invoke',
      description:
        'Call a kith specialist (persistent agent with its own memory) on a task. ' +
        'Give `project` when the work is for a known project that the current directory does not belong to.',
      inputSchema: {
        type: 'object',
        properties: {
          agent: { type: 'string', description: isOwner ? 'Agent name, e.g. branding' : 'Agent name' },
          task: { type: 'string', description: 'What to do' },
          project: { type: 'string', description: 'Project ID from projects.json (optional)' },
        },
        required: ['agent', 'task'],
      },
    })
    return result
  })

  // The account's email address is the owner's: it stays out of the context of a run that isn't theirs, and of their run in
  // a room with other people (the runs `bin/kith` starts with only their own context).
  on('prompt.context', async ($, e, next) => {
    const result = await next(e)
    if ((await runPerson($)) === '' && !(await $.env.get('KITH_ROOM_MEMBERS'))) return result
    return { ...result, blocks: result.blocks.filter((b) => b.name !== 'userEmail') }
  })

  // Every kith spawn, whoever starts it: project + fresh long-term memory go in front of the task.
  // A session in a project that sits in a parent, or has a home, is told so in one line; nothing for any other.
  on('prompt.compose', async ($, e, next) => {
    const result = await next(e)
    if (!projectLine) return result
    return { sections: [...result.sections, { id: 'kith:project', text: projectLine, scope: 'session' as const }] }
  }).catch(($, e, next) => next(e))

  on('agent.spawn', async ($, e, next) => {
    if (!e.subagentType.startsWith('kith:')) return next(e)
    const kith = await kithRoot($, (options.kith_path || options.hq_path))
    const agent = e.subagentType.slice(5)   // after "kith:"
    const cwd = e.cwd ?? (await $.session.cwd())

    // A run for someone other than the owner (KITH_PERSON, from bin/kith) may start only the helpers that person may
    // use, checked as this agent's helper. Fails closed: no answer from kith-auth, or no person named, no spawn.
    const person = (await $.env.get('KITH_PERSON')) ?? ''
    const who = await runPerson($)
    if ((person || who !== '') && !(person && (await mayUse($, kith, person, agent))))
      return { deny: `kith: ${notShared(agent)}` }

    const named = /^<(?:kith|hq) project="([a-z0-9][a-z0-9._-]*)"\/>\n?/.exec(e.prompt)
    let project = named?.[1] ?? ''
    // Anyone but the owner: the only project a helper may get is the run's own (KITH_PROJECT, which bin/kith sets from what
    // the host or owner named). This hook runs outside their sandbox, so neither a name in the prompt nor the folder counts.
    if (who !== '') {
      const own = (await $.env.get('KITH_PROJECT')) ?? ''
      project = !project || project === own ? own : ''
    } else if (!project) {
      const found = await $.process.run([`${kith}/bin/project-id`, cwd], { timeoutMs: 10_000 })
      project = found.exitCode === 0 ? found.stdout.trim() : ''
    }
    const task = named ? e.prompt.slice(named[0].length) : e.prompt
    // The project's parents, closest first (bin/project-id --info): agents read their memory too.
    const info = project ? await $.process.run([`${kith}/bin/project-id`, '--info', project], { timeoutMs: 10_000 }) : null
    const parents = info?.exitCode === 0
      ? info.stdout.trim().split('\n').slice(1).map((l) => l.split('\t')[0]).join(' ')
      : ''
    if (!state) state = (await kithPaths($, kith)).KITH_STATE
    const today = new Date().toISOString().slice(0, 10)

    // Whose memory the helper gets: what kith_facets.py loads (memory and the project's start files), as bin/kith does
    // for the same run. The owner's: kind owner, or the agent's MEMORY.md alone when the load fails. Anyone else's: that
    // person (a bot guest, bot-*, is a guest), failing closed: no memory, never the owner's.
    let memoryBlock = ''
    let sessionsDir = who === null ? '' : `${layout(agent, kith, who).mem}/sessions`
    if (who === '') {
      try {
        const home = lifeOf(agent, kith)
        const out = await $.process.run(['python3', `${kith}/lib/kith_facets.py`, 'load', '--agent', agent, '--home', home,
          '--person-file', layout(agent, kith, '').personFile, '--kind', 'owner', '--person', '', '--rooms', '',
          '--room', (await $.env.get('KITH_ROOM')) ?? '', '--project', project,
          '--agent-md', `${installed[agent] ?? `${home}/role`}/agent.md`, '--json'], { timeoutMs: 10_000 })
        if (out.exitCode !== 0) throw new Error('facets load failed')
        memoryBlock = JSON.parse(out.stdout).block ?? ''
      } catch {
        const memoryFile = `${layout(agent, kith, '').mem}/MEMORY.md`
        const memory = (await $.fs.exists(memoryFile)) ? await $.fs.read(memoryFile) : ''
        memoryBlock = `<long-term-memory path="${memoryFile}">\n${memory}\n</long-term-memory>`
      }
    } else if (who) {
      try {
        const caller = (await $.env.get('KITH_AGENT')) ?? ''
        const res = await $.process.run([`${kith}/bin/kith-auth`, 'resolve', agent, ...(caller && caller !== agent ? ['--via', caller] : [])],
          { timeoutMs: 10_000 })
        const r = JSON.parse(res.stdout)
        const id = String(r.person ?? who)
        if (res.exitCode !== 0 || r.allowed !== 1 || r.owner === 1 || !/^[a-z][a-z0-9-]*$/.test(id)) throw new Error('not resolved')
        const dirs = layout(agent, kith, id)
        sessionsDir = `${dirs.mem}/sessions`
        const rooms = (Array.isArray(r.rooms) ? r.rooms : []).filter((x: unknown) => typeof x === 'string').join(' ')
        const home = lifeOf(agent, kith)
        const out = await $.process.run(['python3', `${kith}/lib/kith_facets.py`, 'load', '--agent', agent, '--home', home,
          '--person-file', dirs.personFile, '--kind', id.startsWith('bot-') ? 'guest' : 'person', '--person', id,
          '--rooms', rooms, '--room', (await $.env.get('KITH_ROOM')) ?? '', '--project', project,
          '--agent-md', `${installed[agent] ?? `${home}/role`}/agent.md`, '--json'], { timeoutMs: 10_000 })
        if (out.exitCode !== 0) throw new Error('facets load failed')
        memoryBlock = JSON.parse(out.stdout).block ?? ''
      } catch {
        memoryBlock = ''
      }
    }

    // The helper's report is the last thing it says: the session file goes first.
    const sessionFile = project && sessionsDir ? `${sessionsDir}/${project}.md` : ''
    const prompt =
      `<session project="${project || 'none'}"${parents ? ` parents="${parents}"` : ''} cwd="${cwd}" date="${today}"/>\n` +
      `${memoryBlock}${memoryBlock ? '\n\n' : ''}${task}` +
      (sessionFile
        ? `\n\n(Before your final report, write ${sessionFile}: task, state, next step, open questions; max 30 lines. ` +
          'Your final message is what the caller receives: make it the report.)'
        : '')

    const startedMs = Date.now()   // before the spawn: a spawn that waits for the run must not date its files before it
    const started = await next({ ...e, prompt })
    if (started.agentId) {
      spawned.set(started.agentId, { agent, project, isNamed: !!named || who !== '', cwd, task, startedMs, sessionsDir })
      const effort = agentEffort.get(agent)
      if (effort) runningEffort.set(started.agentId, effort)
    }
    return started
  }).catch(($, e, next) => next(e)) // never block a spawn because of kith

  // Only requests that carry an effort (the model supports it) get the agent's.
  on('turn.step', async function* ($, e, next) {
    const effort = e.agentId !== undefined ? runningEffort.get(e.agentId) : undefined
    if (effort === undefined || e.effort === undefined) return yield* next(e)
    return yield* next({ ...e, effort: effort as typeof e.effort })
  })

  // The session file is how the next call picks up. Never block here: a second turn would make the nudge's answer the
  // helper's last message, which is what the caller gets as its report. If the helper didn't write the file, write a short
  // note from its last message. The project is resolved now, not at spawn (a rename in between), and a helper resumed with
  // SendMessage is checked against its resume, not its first start.
  on('classic.SubagentStop', async ($, e, next) => {
    // A helper that stops without a turn.complete still answers a waiting invoke.
    if (!reports.has(e.agent_id)) keepReport(e.agent_id, e.last_assistant_message ?? '')
    const run = spawned.get(e.agent_id)
    if (!run) return next(e)
    const kith = await kithRoot($, (options.kith_path || options.hq_path))
    if (!state) state = (await kithPaths($, kith)).KITH_STATE
    let project = run.project
    if (!run.isNamed) {
      const found = await $.process.run([`${kith}/bin/project-id`, run.cwd], { timeoutMs: 10_000 })
      if (found.exitCode === 0 && found.stdout.trim()) project = found.stdout.trim()
    }
    // Done with this run; a helper resumed with SendMessage comes through agent.spawn again under the same id.
    spawned.delete(e.agent_id)
    runningEffort.delete(e.agent_id)
    const startedMs = run.startedMs
    if (!project) return next(e)
    // The dir the spawn pointed the helper at: a guest's run never writes into the owner's sessions.
    const dir = run.sessionsDir ?? `${lifeOf(run.agent, kith)}/memory/sessions`
    if (!dir) return next(e)
    const file = `${dir}/${project}.md`
    const exists = await $.fs.exists(file)
    // Written when any of the agent's session files changed during the run (it may have used another project's name).
    for (const f of (await $.fs.exists(dir)) ? await $.fs.list(dir) : []) {
      if (f.name.endsWith('.md') && f.mtimeMs >= startedMs) return next(e)
    }
    const date = new Date().toISOString().slice(0, 10)
    const last = (e.last_assistant_message ?? '').trim().slice(0, 3000)
    const note =
      `# ${run.agent} on ${project}, ${date} (written by the kith plugin: the agent did not write its session file)\n\n` +
      `Task: ${run.task.replace(/\s+/g, ' ').trim().slice(0, 400)}\n\nLast report:\n${last || '(none)'}\n`
    await $.fs.write(file, exists ? `${(await $.fs.read(file)).trimEnd()}\n\n${note}` : note)
    return next(e)
  }).catch(($, e, next) => next(e))

  // A subagent's report, for mcp__kith__invoke below.
  on('turn.complete', async ($, e, next) => {
    if (e.agentId !== undefined) keepReport(e.agentId, e.answer)
    return next(e)
  }).catch(($, e, next) => next(e))

  on('command.run', { command: 'kith' }, async ($, e) => {
    const kith = await kithRoot($, (options.kith_path || options.hq_path))
    const words = e.args.trim().split(/\s+/).filter(Boolean)
    if (!Object.keys(installed).length) installed = await listAgents($, kith)
    const who = await runPerson($)
    const agents = who === '' ? Object.keys(installed).sort() : await tellShared($, kith, who, specs, told)
    const listed = agents.join(', ') || (who === '' ? '' : 'none')

    if (words.length === 0) {
      let here = (await $.env.get('KITH_PROJECT')) ?? ''
      if (who === '') {
        const found = await $.process.run([`${kith}/bin/project-id`, await $.session.cwd()])
        here = found.exitCode === 0 ? found.stdout.trim() : ''
      }
      return {
        text:
          `kith agents: ${listed}\n` +
          `project here: ${here || 'none'}\n` +
          'Delegate with /kith <agent> [-p project] <task>.',
      }
    }

    const [agent, ...rest] = words
    if (!agents.includes(agent)) return { text: `kith: no agent '${agent}'. Agents: ${listed}` }
    let project = ''
    if (rest[0] === '-p') {
      project = rest[1] ?? ''
      rest.splice(0, 2)
    }
    const task = rest.join(' ')
    if (!task) return { text: `kith: what should ${agent} do? /kith ${agent} [-p project] <task>` }
    return {
      context: [
        `The user asked to delegate this to the kith specialist \`kith:${agent}\`. Call the Agent tool with ` +
          `subagent_type "kith:${agent}" and this prompt, word for word:\n\n` +
          (project ? `<kith project="${project}"/>\n` : '') +
          task +
          '\n\nWhen it reports back, relay what it did and anything it needs from the user.',
      ],
    }
  })

  // The hook's 10 s budget (HookBudget) counts its own code's time and stops only while a `$` call is in flight; a plain
  // wait on a promise counts, and a helper runs far longer. So the wait is a loop of one-second `/bin/sleep` calls
  // through $.process.run, checking the report each time it comes back (`$.clock.sleep` would count against the budget).
  // The helper's own turn.complete (or SubagentStop) fills `reports`; the wait ends on that, or when the caller's turn is
  // interrupted (next.signal), which leaves the helper running. It is capped at INVOKE_WAIT_MS (the host's 20 min for a
  // tool.call): a helper whose report never reaches the hook would otherwise hold an unattended caller for good, so past
  // the cap the caller is told it is still running, with its id. A sleep that comes back at once (non-zero exit, or
  // under INVOKE_POLL_MIN_MS) waited for nothing: three in a row end the wait the same way instead of spinning.
  const INVOKE_WAIT_MS = Number(options.invoke_wait_ms) || 20 * 60_000
  const INVOKE_POLL_MIN_MS = options.invoke_poll_min_ms === undefined ? 500 : Number(options.invoke_poll_min_ms)
  on('tool.call', { tool: 'mcp__kith__invoke' }, async ($, e, next) => {
    const input = e as unknown as { agent: string; task: string; project?: string }
    const prompt = (input.project ? `<kith project="${input.project}"/>\n` : '') + input.task
    // A type the run was not told of can't be started: look again, for one shared since.
    const who = await runPerson($)
    if (who !== '') {
      const kith = await kithRoot($, (options.kith_path || options.hq_path))
      if (!(await tellShared($, kith, who, specs, told)).includes(input.agent))
        return { result: `kith: could not start ${input.agent}: ${notShared(input.agent)}` }
    }
    const started = await $.agent.spawn({
      subagentType: `kith:${input.agent}`,
      description: `kith ${input.agent}`,
      prompt,
    })
    if (started.deny) return { result: `kith: could not start ${input.agent}: ${started.deny}` }
    const id = started.agentId as string
    waiting.add(id)
    const from = Date.now()
    let broken = 0
    try {
      while (!reports.has(id)) {
        if (next.signal.aborted) return { result: `kith: stopped waiting for ${input.agent} (the call was interrupted); it keeps running.` }
        if (Date.now() - from >= INVOKE_WAIT_MS)
          return { result: `kith: ${input.agent} is still running (agent id ${id}); no report within ${Math.round(INVOKE_WAIT_MS / 60_000)} min, so this call stopped waiting. It keeps running.` }
        const slept = Date.now()
        const r = await $.process.run(['/bin/sleep', '1'], { timeoutMs: 10_000 })
        broken = r.exitCode !== 0 || Date.now() - slept < INVOKE_POLL_MIN_MS ? broken + 1 : 0
        if (broken >= 3)
          return { result: `kith: could not wait for ${input.agent} (the wait's sleep kept returning at once); it is still running (agent id ${id}).` }
      }
      const report = reports.get(id)
      reports.delete(id)
      return { result: report || `kith:${input.agent} finished without a report.` }
    } finally {
      waiting.delete(id)
    }
  }).catch(($, e, next) => ({
    // The engine's message can name agents and paths: only the owner reads it.
    result: `kith: invoke failed inside the kith plugin (${next.error.kind}${runWho === '' && next.error.message ? `: ${next.error.message}` : ''}).`,
  }))
}
