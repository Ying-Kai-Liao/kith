// Dev-only: a group with people and their photos (`/group.html`; `?nophotos` for drawn faces only). The real app on the
// demo's fake host, with an invented group and pictures drawn here. Not part of the app build.
import '../demo/bridge'
import { normalizeBot, type Entry } from '@shared/models'
import { FakeHost } from '../demo/fake-host'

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

const drawn = !location.search.includes('nophotos')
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
function seed(host: Host) {
  if (seeded) return
  seeded = true
  const now = Date.now()
  // Only this group and its agent, so the sidebar shows them.
  host.bots.clear()
  host.botGuests = []
  host.bots.set('designer', normalizeBot({ id: 'designer', hqAgent: 'designer', name: 'designer', description: 'Layouts', avatarColor: 'kith:violet', avatarShape: 'blob', backend: 'claude', model: 'sonnet', createdAt: now - 86_400_000, cwd: '/Users/demo' }))
  const group = normalizeBot({ id: 'spring', kind: 'group', members: ['designer'], name: 'Spring menu', description: '', avatarColor: '', avatarShape: 'blob', backend: '', model: null, createdAt: now - 86_400_000, cwd: '' })
  host.bots.set('spring', group)
  let at = 0
  const say = (id: string, minutes: number, kind: Entry['kind'], data: Entry['data']) => {
    at = now - minutes * 60_000
    host.add({ botId: 'spring', threadId: null, kind, data }, id, at, false)
  }
  const by = (person: string, text: string) => ({ text, status: 'sent', sender: { person, personName: guests.find((g) => g.personId === person)!.name } })
  for (const [i, g] of guests.entries()) say(`join-${g.personId}`, 30 - i, 'notice', { notice: 'personJoined', person: { id: g.personId, name: g.name }, style: 'info', text: `${g.name} joined · sees from here` })
  say('m1', 20, 'user', by('ines', 'Breakfast goes first now.'))
  say('m2', 20, 'user', by('ines', 'The pear tart is off.'))
  say('m3', 17, 'user', by('callum', '@Ines Duarte the printer needs the file by four. A5, folded once.'))
  say('m4', 15, 'user', { text: '@designer breakfast first, no back photo, A5 folded.', status: 'sent' })
  say('m5', 12, 'agent', { text: 'The back is plain.\nBreakfast leads and the tart is out.', final: true, author: 'designer' })
  say('m6', 10, 'user', by('ines', '> The back is plain.\n\n@Rowan Pike can you send it?'))
  say('m7', 2, 'user', by('lin', '週六的攤位我可以早上七點到。'))
  say('m8', 1, 'user', by('max', 'I can bring the sign, if someone tells me the size.'))
  for (const bot of host.bots.values()) bot.rev = ++host.rev
  host.stays = guests.map((g, i) => ({ room: 'spring', person: g.personId, joinedGen: i + 1, leftGen: null }))
  group.lastMessage = '林書瑜: 週六的攤位我可以早上七點到。'
  group.lastAt = at
}

const call = FakeHost.prototype.call
FakeHost.prototype.call = async function (this: Host, method: string, body: Record<string, unknown>) {
  await hashed
  seed(this)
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
window.kith.account.state = async () => ({ ...(await signedIn()), user: { userId: 'user-rowan', email: null, avatarURL: null, photos: [], name: 'Rowan Pike', hasImage: false } })
window.kith.debugOpen = 'Spring menu'
void import('../main')
