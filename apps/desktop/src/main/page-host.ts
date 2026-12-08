// The in-app page host: an agent's shared .html or .md file shown in its own window, served from `kith-page://` on a
// session of its own (in memory, no app preload, no app data). The rules are in shared/page-host.ts; the wiring is here.
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { app, BrowserWindow, ipcMain, nativeTheme, protocol, session, shell, type WebContents } from 'electron'
import { isSafeExternalURL } from '../shared/navigation'
import {
  composePage, gestureAllows, HOST_FILES, navigationFor, PAGE_PARTITION, PAGE_SCHEME, pageKind, pageTitle, pageURL, refusingPages, requestAllowed,
  routePageURL, windowTitle, type PageKind,
} from '../shared/page-host'
import { fromRenderer } from './ipc-guard'

/** A page's bytes live here while its window is open, and no longer. */
interface OpenPage { name: string; kind: PageKind; bytes: Uint8Array; window: BrowserWindow }
const pages = new Map<string, OpenPage>()
/** The key the app gave a page (a shared file's id) to its id for this open, so the same file focuses its window. */
const openKeys = new Map<string, string>()
const MAX_PAGE_BYTES = 25_000_000

/** Before the app is ready: the scheme must be privileged (standard, so relative links resolve; secure, so scripts load). */
export function registerPageScheme() {
  protocol.registerSchemesAsPrivileged([{ scheme: PAGE_SCHEME, privileges: { standard: true, secure: true, supportFetchAPI: true } }])
}

const pageSession = () => session.fromPartition(PAGE_PARTITION)

/** apps/shared/page-host: beside the app in a checkout, in Resources/page-host once packaged (electron-builder.yml). */
const hostRoot = () => (app.isPackaged ? join(process.resourcesPath, 'page-host') : join(app.getAppPath(), '../shared/page-host'))

const hostFileCache = new Map<string, Buffer | null>()
async function hostFile(file: string): Promise<Buffer | null> {
  const spec = HOST_FILES[file]
  if (!spec) return null
  if (!hostFileCache.has(file)) hostFileCache.set(file, await readFile(join(hostRoot(), spec.dir, file)).catch(() => null))
  return hostFileCache.get(file) ?? null
}

const text = (body: string | Uint8Array, type: string, status = 200) =>
  new Response(body as BodyInit, { status, headers: { 'content-type': type, 'cache-control': 'no-store' } })

async function serve(url: string): Promise<Response> {
  const route = routePageURL(url, (id) => pages.has(id))
  if (route.kind === 'deny') return text('Not found', 'text/plain', 404)
  if (route.kind === 'host') {
    const bytes = await hostFile(route.file)
    return bytes ? text(bytes, HOST_FILES[route.file]!.type) : text('Not found', 'text/plain', 404)
  }
  const page = pages.get(route.id)
  // Only the page's own file: the app holds one file's bytes, so there is no folder to serve.
  if (!page || route.file !== page.name) return text('Not found', 'text/plain', 404)
  const css = (await hostFile('page-host.css'))?.toString('utf8') ?? ''
  return text(composePage(page.kind, page.name, page.bytes, css), 'text/html; charset=utf-8')
}

function openExternally(url: string) {
  if (isSafeExternalURL(url)) void shell.openExternal(url)
}

/** A page window goes nowhere but its own page; web links open in the browser (the app-wide guard in index.ts skips it). */
function guard(contents: WebContents, id: string) {
  // A link opens the browser only for a click or key in this page just before it, once: a script can't open tabs by itself.
  let lastGesture = 0
  contents.on('input-event', (_e, input) => {
    if (input.type === 'mouseDown' || input.type === 'keyDown' || input.type === 'rawKeyDown') lastGesture = Date.now()
  })
  const external = (url: string) => {
    if (!gestureAllows(lastGesture, Date.now())) return
    lastGesture = 0
    openExternally(url)
  }
  const on = (event: { preventDefault(): void }, url: string) => {
    const verdict = navigationFor(url, id)
    if (verdict === 'allow') return
    event.preventDefault()
    if (verdict === 'external') external(url)
  }
  contents.on('will-navigate', on)
  contents.on('will-redirect', on)
  contents.setWindowOpenHandler(({ url }) => {
    if (navigationFor(url, id) === 'external') external(url)
    return { action: 'deny' }
  })
  // ⌘+ ⌘− ⌘0 are the app menu's text size; here they zoom the open diagram, so the menu never sees them.
  contents.on('before-input-event', (event, input) => {
    if (input.type !== 'keyDown' || !(input.meta || input.control) || input.alt) return
    const what = input.key === '=' || input.key === '+' ? 'in' : input.key === '-' ? 'out' : input.key === '0' ? 'fit' : null
    if (!what) return
    event.preventDefault()
    contents.send('kith-page:zoom', what)
  })
}

/** True for a web contents on the page session: index.ts leaves it to `guard` instead of the app-wide rule. */
export const isPageContents = (contents: WebContents) => contents.session === pageSession()

const background = () => (nativeTheme.shouldUseDarkColors ? '#0A0A0A' : '#FFFFFF')

/** `source` is who shared the page (an agent or person), named in the window title. */
export async function openPage(key: string, name: string, bytes: Uint8Array, source: string | null = null) {
  const kind = pageKind(name)
  if (!kind) throw new Error('Not a page')
  const open = pages.get(openKeys.get(key) ?? '')
  if (open) {
    if (open.window.isMinimized()) open.window.restore()
    open.window.show()
    open.window.focus()
    return
  }
  // A new random id for each open: another page can't guess it, frame it or reuse it from an earlier open.
  const id = 'p' + randomBytes(12).toString('hex')
  const window = new BrowserWindow({
    width: 900,
    height: 1000,
    title: windowTitle(pageTitle(kind, name, bytes), source),
    backgroundColor: background(),
    webPreferences: {
      session: pageSession(),
      preload: join(__dirname, '../preload/page.js'),
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webviewTag: false,
      spellcheck: false,
    },
  })
  pages.set(id, { name, kind, bytes, window })
  openKeys.set(key, id)
  guard(window.webContents, id)
  // The page's <title> must not rename the window to something other than the one the app chose.
  window.webContents.on('page-title-updated', (e) => e.preventDefault())
  const recolor = () => { if (!window.isDestroyed()) window.setBackgroundColor(background()) }
  nativeTheme.on('updated', recolor)
  window.on('closed', () => {
    nativeTheme.removeListener('updated', recolor)
    pages.delete(id)
    openKeys.delete(key)
  })
  await window.loadURL(pageURL(id, name))
}

export function registerPageHost() {
  const ses = pageSession()
  ses.protocol.handle(PAGE_SCHEME, (request) => serve(request.url))
  // No URL filter: everything but our scheme, data, blob and public https/wss is cancelled, so a page can't reach a service on
  // this Mac or its network (http://localhost is not "mixed content"). A page's own CDN mermaid is cancelled here too (SPEC §2).
  ses.webRequest.onBeforeRequest((details, done) => done({ cancel: !requestAllowed(details.url) }))
  ses.on('will-download', (event) => event.preventDefault())
  ses.setPermissionRequestHandler((_wc, _permission, done) => done(false))
  ses.setPermissionCheckHandler(() => false)
  ipcMain.handle('pages:open', fromRenderer(async (_e, key: unknown, name: unknown, bytes: unknown, source: unknown) => {
    if (typeof key !== 'string' || !key || key.length > 200 || typeof name !== 'string' || name.length > 255) throw new Error('Not a page')
    if (!(bytes instanceof Uint8Array) || bytes.length > MAX_PAGE_BYTES) throw new Error('Not a page')
    await openPage(key, name, bytes, typeof source === 'string' && source ? source.slice(0, 80) : null)
  }))
  if (!app.isPackaged && process.env.KITH_PAGE_DEMO) void demo(process.env.KITH_PAGE_DEMO)
}

/** Before any `ipcMain.handle` or `.on`: no channel of the app answers a sender on the page session, whatever its own checks. */
export function refusePageSenders() {
  const isPage = (e: { sender: WebContents }) => isPageContents(e.sender)
  const handle = ipcMain.handle.bind(ipcMain)
  const handleOnce = ipcMain.handleOnce.bind(ipcMain)
  ipcMain.handle = (channel, listener) => handle(channel, refusingPages(listener, isPage))
  ipcMain.handleOnce = (channel, listener) => handleOnce(channel, refusingPages(listener, isPage))
  // A plain listener has nobody to reject to: it is skipped (a sync one answers null).
  const quiet = <A extends unknown[]>(listener: (e: Electron.IpcMainEvent, ...args: A) => void) => (e: Electron.IpcMainEvent, ...args: A) => {
    if (isPage(e)) { e.returnValue = null; return }
    listener(e, ...args)
  }
  const on = ipcMain.on.bind(ipcMain)
  const once = ipcMain.once.bind(ipcMain)
  ipcMain.on = (channel, listener) => on(channel, quiet(listener))
  ipcMain.once = (channel, listener) => once(channel, quiet(listener))
}

const FIXTURES = ['a-plan-review.html', 'b-full-page-cdn.html', 'c-notes.md']

/** Development only: `KITH_PAGE_DEMO=all` (or a comma list of fixture names) opens the fixtures in apps/shared/page-host. */
async function demo(which: string) {
  const names = which === 'all' ? FIXTURES : which.split(',').map((n) => n.trim()).filter((n) => FIXTURES.includes(n))
  for (const name of names) {
    const bytes = await readFile(join(hostRoot(), 'fixtures', name)).catch(() => null)
    if (bytes) await openPage(`demo:${name}`, name, new Uint8Array(bytes)).catch(console.error)
  }
}
