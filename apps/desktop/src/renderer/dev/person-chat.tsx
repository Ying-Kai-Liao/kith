// Dev-only: the web client's one-to-one chat with its drawn faces and two web links (`/person-chat.html`). Invented people, no cloud.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../web/web.css'
import { Observable } from '../lib/observable'
import type { PersonChat } from '../web/person-chat'
import { PeopleSection, PersonChatView } from '../web/PersonChatViews'

const contacts = [['user_callum', 'Callum Bright'], ['user_ines', 'Ines Duarte'], ['user_sam', '林書瑜']].map(([userId, name], i) => ({ contactId: `c${i}`, other: { userId, name }, role: 'contact', epoch: 1, base: 0, live: true }))
const at = Date.now() - 600_000
const item = (msgId: string, mine: boolean, text: string) => ({ msgId, contactId: 'c0', epoch: 1, mine, text, ts: at + Number(msgId) * 60_000, state: 'ok' })
const thread = [item('1', false, 'The printer needs the file by four.'), item('2', true, 'Sending it now.'), item('3', false, 'This is the paper: https://northgateprint.example/a5.'), item('4', true, 'Ordered. www.northgateprint.example')]

class Fake extends Observable {
  visible = true
  hasBox = true
  me = 'user_owner'
  rows = () => contacts.map((c, i) => ({ contactId: c.contactId, name: c.other.name, line: i ? 'No messages yet' : 'You: Sending it now.', failed: false, ts: i ? null : at, unread: 0, removed: false }))
  contact = (id: string) => contacts.find((c) => c.contactId === id)
  thread = (id: string) => (id === 'c0' ? thread : [])
  draft = () => ''
  markRead = async () => {}
  setDraft = async () => {}
}
const chat = new Fake() as unknown as PersonChat

createRoot(document.getElementById('root')!).render(
  <div className="web-main" data-view="list" style={{ display: 'flex', height: '100vh' }}>
    <nav className="web-list" aria-label="Chats"><PeopleSection chat={chat} selected="c0" onOpen={() => {}} /></nav>
    <div className="web-thread" style={{ height: '100%' }}><PersonChatView chat={chat} contactId="c0" /></div>
  </div>,
)
