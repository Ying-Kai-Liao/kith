import assert from 'node:assert/strict'
import { chmod, mkdir, mkdtemp, readdir, readFile, symlink, utimes, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { projectFiles } from './project-files.ts'

async function setup() {
  const root = await mkdtemp(join(tmpdir(), 'kith-files-'))
  const opened: string[] = []
  const shown: string[] = []
  const listed: { id: string; name: string; path?: string }[] = []
  const folder = join(root, 'fetched')
  const files = projectFiles({
    host: async <T>() => ({ projects: [{ project: { id: 'kith' }, files: listed }] }) as T,
    folder,
    shell: { openPath: async (p) => (opened.push(p), ''), showItemInFolder: (p) => void shown.push(p) },
  })
  const add = async (name: string, body = 'x') => {
    const path = join(root, name)
    await writeFile(path, body)
    listed.push({ id: name, name, path })
    return path
  }
  return { root, folder, files, opened, shown, listed, add }
}

test("this Mac's file is opened by the path this Mac's host gave for its id, and nothing else", async () => {
  const { root, files, opened, shown, listed, add } = await setup()
  const doc = await add('a.md')
  assert.deepEqual(await files.openLocal('kith', 'a.md'), { error: null })
  assert.deepEqual(opened, [doc])

  const script = await add('run.command')
  const exec = await add('tool.txt')
  await chmod(exec, 0o755)
  const alias = await add('alias.pdf', 'book\0\0\0\0mark\0\0\0\0')
  const app = join(root, 'plain')
  await mkdir(join(app, 'Contents'), { recursive: true })
  listed.push({ id: 'plain', name: 'plain', path: app })
  for (const id of ['run.command', 'tool.txt', 'alias.pdf', 'plain']) await files.openLocal('kith', id)
  assert.deepEqual(shown, [script, exec, alias, app])
  assert.equal(opened.length, 1)

  const link = join(root, 'link.md')
  await symlink(doc, link)
  listed.push({ id: 'link', name: 'link.md', path: link }, { id: 'gone', name: 'g.md', path: join(root, 'g.md') }, { id: 'rel', name: 'a.md', path: 'a.md' })
  for (const id of ['link', 'gone', 'rel', 'not-listed', doc]) {
    assert.deepEqual(await files.openLocal('kith', id), { error: 'That file is no longer on the host computer.' }, id)
  }
  assert.equal(opened.length, 1)
})

const meta = (name: string, size: number) => ({ computerId: 'mini', project: 'kith', id: name, name, size })

test('a fetched file stays inside the app folder whatever its name says, and opens by the same rule', async () => {
  const { folder, files, opened, shown } = await setup()
  const handle = await files.begin(1, meta('../../x.md', 5))
  await assert.rejects(files.write(2, handle, 0, new Uint8Array(5)), /Unknown download/)
  await assert.rejects(files.write(1, handle, 3, new Uint8Array(2)), /Invalid file chunk/)
  await assert.rejects(files.write(1, handle, 0, new Uint8Array(6)), /Invalid file chunk/)
  await files.write(1, handle, 0, new TextEncoder().encode('hello'))
  assert.deepEqual(await files.finish(1, handle), { error: null })
  const [dir] = await readdir(folder)
  assert.deepEqual(opened, [join(folder, dir, '_.._x.md')])
  assert.equal(await readFile(opened[0], 'utf8'), 'hello')

  const run = await files.begin(1, meta('setup.command', 0))
  await files.finish(1, run)
  assert.equal(shown.length, 1)
  assert.equal(opened.length, 1)
})

test('a cut-off fetch leaves nothing, and old copies are cleared', async () => {
  const { folder, files, opened } = await setup()
  const short = await files.begin(1, meta('a.md', 5))
  await assert.rejects(files.finish(1, short), /truncated/)
  await files.cancel(1, short)
  const [dir] = await readdir(folder)
  assert.deepEqual(await readdir(join(folder, dir)), [])
  assert.equal(opened.length, 0)
  const old = new Date(Date.now() - 4 * 86_400_000)
  await utimes(join(folder, dir), old, old)
  await files.clean()
  assert.deepEqual(await readdir(folder), [])
  await assert.rejects(files.begin(1, meta('big.mp4', 200 * 1024 * 1024)), /Invalid file/)
})
