// Dev-only: "What's your name?" (`/name.html`, `?s=later` for the skippable one, `?s=change` for the owner's Change name,
// `?nophotos` where photos don't work yet).
// Fakes only. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../views/people/people.css'
import type { Person } from '@shared/people'
import { Sheet } from '../components/Overlay'
import { account } from '../store/account'
import type { BotStore } from '../store/bot-store'
import { peopleFor } from '../store/people-store'
import { NameForm } from '../views/account/NameForm'
import { PersonSheetBody } from '../views/people/PersonSheet'
import skyImage from '../assets/sky/sky-header-day.webp'

const scene = new URLSearchParams(location.search).get('s') ?? 'join'
// `?photo`: the person already has a picture. `?typed=<name>`: the field filled as if typed.
const query = new URLSearchParams(location.search)
const picture = query.has('photo') ? skyImage : null
account.user = { userId: 'user-ada', email: null, avatarURL: picture, photos: [], name: null, hasImage: !!picture }

const ines: Person = { personId: 'guest-1', name: 'Ines Duarte', typedName: 'Neighbour', agents: {}, everyoneAgents: {}, createdAt: 1, projects: [], joined: true, openInvites: 0, devices: [], autoBots: false, revoked: false }
const store = { roster: [], connection: { kind: 'offline' }, client: null, ready: async () => new Promise(() => {}) } as unknown as BotStore
peopleFor(store).people = [ines]
peopleFor(store).supported = true

createRoot(document.getElementById('root')!).render(
  <Sheet open onClose={() => {}} width={380} className={scene === 'change' ? 'settings-sheet' : 'name-sheet'}>
    {scene === 'change'
      ? <PersonSheetBody store={store} opened={ines} userId={null} onDone={() => {}} />
      : <NameForm place={{ owner: 'Rowan', room: 'Spring menu', photos: !query.has('nophotos') }} action={scene === 'later' ? 'Save' : 'Join Spring menu'} onSkip={scene === 'later' ? () => {} : undefined} />}
  </Sheet>,
)

// React reads the value through the element's own setter, so a plain assignment would not be noticed.
const typed = query.get('typed')
if (typed) setTimeout(() => {
  const input = document.querySelector<HTMLInputElement>('.name-field')!
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, typed)
  input.dispatchEvent(new Event('input', { bubbles: true }))
}, 300)
// `?s=change&edit`: the sheet's More menu, then Change name.
const press = (label: string) => [...document.querySelectorAll('button, [role=menuitem]')].find((b) => (b.getAttribute('aria-label') ?? b.getAttribute('title') ?? b.textContent) === label)?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
if (query.has('edit')) {
  setTimeout(() => press('More'), 300)
  setTimeout(() => press('Change name'), 700)
}
