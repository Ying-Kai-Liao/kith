// Dev-only: a group with people and their photos (`/group.html`; `?nophotos` for drawn faces only; `?member` for Ines,
// who was invited, `?member&pair` for a group of the two of them, and `?member&old` for her on a host that sends no agent pictures). The real app on the demo's fake
// host, with an invented group and pictures drawn here. Not part of the app build.
// `?scene=links` adds messages with web links, `?scene=cards` a question card with the working line under it, and
// `?scene=left` someone joining and leaving. `?keyless` is a member on a host that sends no person keys.
// The viewer has a photo, so the one-time "your groups now see your photo" line shows once per account: `dev.forget()` in
// the console brings it back after a reload, `dev.say()` adds a later message, and Change photo really changes it.
// Rows and the Notifications switch: `?list` adds the other rows (muted, only an agent answered, counts) and opens
// an empty group so Spring menu stays unread, `?muted` starts it muted, `?fail` refuses the switch; `?old` is a host
// that sends neither `unreadPeople` nor `muted` and has no `muteRoom`.
import '../demo/bridge'
import { normalizeBot, type Entry } from '@shared/models'
import { FakeHost } from '../demo/fake-host'
import { BotMirror } from '../store/bot-mirror'

/** A drawn portrait: a plain ground, shoulders and a head. Nobody's photo. */
function portrait(ground: string, shirt: string, hair: string): Uint8Array {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 192
  const ctx = canvas.getContext('2d')!
  const disc = (color: string, x: number, y: number, rx: number, ry: number) => {
    ctx.fillStyle = color
    ctx.beginPath()
    ctx.ellipse(x, y, rx, ry, 0, 0, Math.PI * 2)
    ctx.fill()
  }
  ctx.fillStyle = ground
  ctx.fillRect(0, 0, 192, 192)
  disc(shirt, 96, 200, 76, 62)
  disc(hair, 96, 82, 48, 54)
  disc('#d9a98a', 96, 96, 36, 44)
  disc('#2b2220', 82, 90, 4, 4)
  disc('#2b2220', 110, 90, 4, 4)
  return Uint8Array.from(atob(canvas.toDataURL('image/png').split(',')[1]!), (c) => c.charCodeAt(0))
}

const query = new URLSearchParams(location.search)
const drawn = !query.has('nophotos')
const member = query.has('member')
const list = query.has('list')
const old = query.has('old')
// An invited person's app: no bots of its own for the room's agents.
if (member) Object.defineProperty(BotMirror.prototype, 'role', { get: () => 'member' })
const photos: Record<string, Uint8Array> = drawn
  ? { p_ines: portrait('#8fb8a8', '#2f4858', '#3b2a22'), p_callum: portrait('#e0b070', '#5a3d5c', '#8a5a2b'), owner: portrait('#9aa8d8', '#1f3b4d', '#1c1a1a') }
  : {}
const hashes = new Map<string, string>()
const hashed = Promise.all(
  Object.entries(photos).map(async ([key, bytes]) => {
    const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource)
    hashes.set(key, [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join(''))
  }),
)

const guests = [
  { personId: 'ines', key: 'p_ines', name: 'Ines Duarte' },
  { personId: 'callum', key: 'p_callum', name: 'Callum Bright' },
  { personId: 'lin', key: 'p_lin', name: '林書瑜' },
  { personId: 'max', key: 'p_max', name: 'Maximiliane von Hohenberg-Featherstone' },
]

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Host = any
let seeded = false
let live: Host = null
function seed(host: Host) {
  live = host
  if (seeded) return
  seeded = true
  const now = Date.now()
  // Only this group and its agent, so the sidebar shows them.
  host.bots.clear()
  host.botGuests = []
  if (!member) host.bots.set('designer', normalizeBot({ id: 'designer', hqAgent: 'designer', name: 'designer', description: 'Layouts', avatarColor: 'kith:violet', avatarShape: 'blob', backend: 'claude', model: 'sonnet', createdAt: now - 86_400_000, cwd: '/Users/demo' }))
  const group = normalizeBot({ id: 'spring', kind: 'group', members: ['designer'], name: 'Spring menu', description: '', avatarColor: '', avatarShape: 'blob', backend: '', model: null, createdAt: now - 86_400_000, cwd: '' })
  host.bots.set('spring', group)
  let at = 0
  const say = (id: string, minutes: number, kind: Entry['kind'], data: Entry['data']) => {
    at = now - minutes * 60_000
    host.add({ botId: 'spring', threadId: null, kind, data }, id, at, false)
  }
  // An invited person is told of others by their room key, and knows their own by the nonce they sent.
  const by = (person: string, text: string) => {
    const g = guests.find((x) => x.personId === person)!
    return { text, status: 'sent', sender: { person: member ? g.key : person, name: g.name }, ...(member && person === 'ines' ? { clientNonce: text } : {}) }
  }
  if (!member) for (const [i, g] of guests.entries()) say(`join-${g.personId}`, 30 - i, 'notice', { notice: 'personJoined', person: { id: g.personId, name: g.name }, style: 'info', text: `${g.name} joined · sees messages from here` })
  say('m1', 20, 'user', by('ines', 'Breakfast goes first now.'))
  say('m2', 20, 'user', by('ines', 'The pear tart is off.'))
  say('m3', 17, 'user', by('callum', '@Ines Duarte the printer needs the file by four. A5, folded once.'))
  say('m4', 15, 'user', { text: '@designer breakfast first, no back photo, A5 folded.', status: 'sent' })
  say('m5', 12, 'agent', { text: 'The back is plain.\nBreakfast leads and the tart is out.', final: true, author: 'designer' })
  say('m6', 10, 'user', by('ines', '> The back is plain.\n\n@Rowan Pike can you send it?'))
  say('m7', 2, 'user', by('lin', '週六的攤位我可以早上七點到。'))
  say('m8', 1, 'user', by('max', 'I can bring the sign, if someone tells me the size.'))
  const scene = query.get('scene')
  if (scene === 'links') {
    say('l1', 1, 'user', by('ines', 'This is the paper: https://northgateprint.example/a5.'))
    say('l2', 1, 'user', by('ines', 'And the long one: https://northgateprint.example/orders/spring-menu/a5-folded-once?proof=2'))
    say('l3', 1, 'user', { text: 'Ordered. www.northgateprint.example', status: 'sent', ...(member ? { sender: { person: 'p_callum', name: 'Callum Bright' } } : {}) })
    say('l4', 1, 'agent', { text: 'The size is in [their print guide](https://northgateprint.example/guide), or at www.northgateprint.example/sizes (A5).', final: true, author: 'designer' })
  }
  if (scene === 'left') {
    const line = (id: string, joined: boolean, person: string, name: string) =>
      say(id, 1, 'notice', { notice: joined ? 'personJoined' : 'personLeft', person: { id: person, name }, text: `${name} ${joined ? 'joined' : 'left'}` })
    line('n1', true, member ? 'p_callum' : 'callum', 'Callum Bright')
    line('n2', false, member ? 'p_callum' : 'callum', 'Callum Bright')
    say('n3', 0.5, 'user', by('ines', 'See you Saturday.'))
  }
  if (scene === 'cards') {
    say('c1', 1, 'agent', { text: 'Breakfast leads now.', final: true, author: 'designer' })
    say('c2', 1, 'permission', { title: 'Which paper for the menu?', toolKind: 'question', status: 'pending', author: 'designer', agent: 'designer', options: [{ optionId: 'matt', name: 'Matt', kind: 'choice' }, { optionId: 'uncoated', name: 'Uncoated', kind: 'choice' }] })
    say('c3', 0.8, 'user', by('ines', 'Matt, please.'))
    say('c4', 0.6, 'permission', { title: 'Send the file to the printer', toolKind: 'execute', status: 'pending', author: 'designer', agent: 'designer', command: 'send menu.pdf', intent: 'Send the menu to the printer', options: [{ optionId: 'a', name: 'Allow once', kind: 'allow_once' }, { optionId: 'd', name: 'Deny', kind: 'reject_once' }] })
    say('c5', 0.4, 'user', by('callum', 'Go on.'))
    const designer = host.bots.get('designer')
    if (designer) Object.assign(designer, { status: 'working', workingChat: 'spring', startedAt: now - 12_000, activity: 'Edit `menu.md`' })
    Object.assign(group, { status: 'working', workingChat: 'spring', startedAt: now - 12_000, activity: 'Edit `menu.md`' })
  }
  host.stays = guests.map((g, i) => ({ room: 'spring', person: g.personId, joinedGen: i + 1, leftGen: null }))
  group.lastAt = at
  // An invited person is sent no row for a room: their app makes the preview from the messages.
  if (!member) group.lastMessage = 'Ines Duarte: @Rowan Pike can you send it?'
  if (!old) group.unreadPeople = 0
  if (list) {
    group.unread = 2
    if (!old) group.unreadPeople = 2
    host.entries = host.entries.filter((e: Entry) => e.id !== 'm7' && e.id !== 'm8')
    group.lastAt = now - 10 * 60_000
  }
  if (query.has('muted')) {
    host.muted.add('spring')
    if (!member) group.notify = false
  }
  if (list && !member) addRows(host, now)
  for (const bot of host.bots.values()) bot.rev = ++host.rev
}

/** The drawing's other rows, in the owner's list. */
function addRows(host: Host, now: number) {
  const designer = host.bots.get('designer')
  Object.assign(designer, { unread: 1, lastMessage: 'The A5 file is in Files.', lastAt: now - 12 * 60_000 })
  const row = (id: string, name: string, minutes: number, more: Record<string, unknown>) =>
    host.bots.set(id, normalizeBot({ id, kind: 'group', name, members: ['designer'], description: '', avatarColor: '', avatarShape: 'blob', backend: '', model: null, createdAt: now - 86_400_000 * 3, cwd: '', unreadPeople: old ? undefined : 0, lastAt: now - minutes * 60_000, ...more }))
  // Muted shows only on a group with people, so these two have someone in them.
  row('stall', 'Market stall', 18, { notify: false, unread: 5, unreadPeople: old ? undefined : 5, lastMessage: '林書瑜: 桌子要帶幾張？' })
  row('van', 'Van share', 2 * 24 * 60, { notify: false, members: [], lastMessage: 'You: I’ll bring the keys.' })
  // Only an agent answered here: the dot.
  row('print', 'Print run', 3 * 24 * 60, { members: ['designer', 'coder'], unread: 1 })
  row('new', 'New group', 4 * 24 * 60, { members: [] })
  host.bots.set('coder', normalizeBot({ id: 'coder', hqAgent: 'coder', name: 'coder', description: '', avatarColor: 'kith:mint', avatarShape: 'blob', backend: 'claude', model: 'sonnet', createdAt: now - 86_400_000, cwd: '/Users/demo', lastAt: now - 5 * 24 * 60 * 60_000 }))
  for (const [room, person] of [['stall', 'lin'], ['van', 'max']] as const) host.stays.push({ room, person, joinedGen: 1, leftGen: null })
}

const call = FakeHost.prototype.call
FakeHost.prototype.call = async function (this: Host, method: string, body: Record<string, unknown>) {
  await hashed
  seed(this)
  if (method === 'myRooms' && member) {
    const picture = query.has('old') ? {} : { avatar: { source: 'crew:designer', color: 'kith:violet', shape: 'blob' } }
    return {
      rooms: [{
        unread: this.bots.get('spring').unread,
        ...(old ? {} : { unreadPeople: this.bots.get('spring').unreadPeople, muted: this.muted.has('spring') }),
        id: 'spring', name: 'Spring menu', agents: ['designer'], agentList: [{ id: 'designer', name: 'designer', ...picture }], ownerName: 'Rowan Pike', stay: 1,
        members: [{ name: 'Rowan Pike', owner: true, you: false, photo: hashes.get('owner') }, ...guests.filter((g) => !query.has('pair') || g.personId === 'ines').map((g) => ({ name: g.name, owner: false, you: g.personId === 'ines', ...(query.has('keyless') ? {} : { key: g.key, photo: hashes.get(g.key) }) }))],
      }],
    }
  }
  // The demo's history is empty, and a person's app reads a room through it.
  if (method === 'history' && member && body.botId === 'spring') return { entries: this.entries.filter((e: Entry) => e.botId === 'spring'), conversation: null }
  if (method === 'muteRoom' && old) throw Object.assign(new Error('Unknown method.'), { status: 404 })
  if (method === 'muteRoom' && query.has('fail')) throw Object.assign(new Error('refused'), { status: 400 })
  if (method === 'updateBot' && query.has('fail')) throw Object.assign(new Error("Couldn't save that. Try again."), { status: 400 })
  if (method === 'people') {
    return {
      ownerPhoto: hashes.get('owner') ?? null,
      people: guests.map((g) => ({ ...g, photo: hashes.get(g.key) ?? null, agents: { designer: 'guest' }, everyoneAgents: {}, projects: [], joined: true, openInvites: 0, devices: [], autoBots: false, revoked: false })),
    }
  }
  if (method === 'roomPhoto') {
    const bytes = photos[(body.key as string | undefined) ?? 'owner']
    if (!bytes) throw Object.assign(new Error('no photo'), { status: 404 })
    return { data: btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '') }
  }
  return call.call(this, method, body)
}

const signedIn = window.kith.account.state.bind(window.kith.account)
const dataURL = (bytes: Uint8Array, type = 'image/png') => `data:${type};base64,${btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(''))}`
const mine = photos[member ? 'p_ines' : 'owner']
let avatarURL = mine ? dataURL(mine) : null
const signedInState = async () => ({ ...(await signedIn()), user: { userId: member ? 'user-ines' : 'user-rowan', email: null, avatarURL, photos: [], name: member ? 'Ines Duarte' : 'Rowan Pike', hasImage: !!avatarURL } })
window.kith.account.state = signedInState
const listeners = new Set<(s: Awaited<ReturnType<typeof signedInState>>) => void>()
window.kith.account.onChange = (listen) => {
  listeners.add(listen)
  return () => void listeners.delete(listen)
}
window.kith.account.setProfileImage = async (source) => {
  avatarURL = source.kind === 'url' ? source.url : dataURL(new Uint8Array(source.bytes), source.type)
  const state = await signedInState()
  for (const listen of listeners) listen(state)
  return null
}

// A person is sent a room's entries and never its row.
if (member) {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const proto = FakeHost.prototype as any
  const emit = proto.emit
  proto.emit = function (this: Host, event: { type: string; bot?: { id: string } }) {
    if (event.type !== 'bot' || event.bot?.id !== 'spring') emit.call(this, event)
  }
}

let later = 0
Object.assign(window, {
  dev: {
    say(text = 'Printed. I’ll bring them on Saturday.') {
      const data = { text, status: 'sent', sender: { person: member ? 'p_callum' : 'callum', name: 'Callum Bright' } }
      live!.add({ botId: 'spring', threadId: null, kind: 'user', data }, `later-${++later}`)
    },
    forget() {
      for (const key of Object.keys(localStorage)) if (key.startsWith('kith.photoTold.')) localStorage.removeItem(key)
    },
  },
})
window.kith.debugOpen = list ? 'New group' : 'Spring menu'
void import('../main')
