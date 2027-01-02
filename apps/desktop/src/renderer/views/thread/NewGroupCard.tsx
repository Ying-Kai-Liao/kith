import type { Bot } from '@shared/models'
import { linkJoins, notInCard } from '@shared/new-group'
import { roomParts } from '@shared/room-people'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { PersonFace } from '../../components/kith/PersonFace'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useStore } from '../../store/context'
import { newGroupOf } from '../../store/new-group-store'
import { InviteLinkCard, inviteLife } from '../settings/InviteSheet'
import { useGroupFaces } from './people/people-chat'
import './room-people.css'

/**
 * Above the box of a group just made with people: who isn't in yet, with Try again, or the link nobody has. And the new
 * person's link over the chat. Nothing for any other group.
 */
export function NewGroupCard({ group }: { group: Bot }) {
  const store = useStore()
  const made = useModel(newGroupOf(store, group.id))
  const faces = useGroupFaces(store, group)
  if (!made) return null
  const card = notInCard(made.people, made.linkFailed)
  const waiting = !card && made.invite && !made.showingLink && !made.linkDone ? made.invite : null
  const first = made.people.find((j) => j.failed !== null)
  const ref = first ? faces.face(group.id, first.personId) : null
  return (
    <>
      {card || waiting ? (
        <div className="new-group-card" role="status">
          {first && ref ? <PersonFace seed={ref.seed} sky={ref.sky} name={first.name} src={faces.photo(group.id, ref)} size={28} /> : <span className="new-group-card-link"><Icon name="link" size={14} color="var(--secondary)" /></span>}
          <span className="new-group-card-text">
            <Text as="div" weight="semibold" tone="text">{card ? card.title : 'Nobody has the link yet'}</Text>
            {(card ? card.lines : [inviteLife(waiting!.expiresAt, Date.now()).replace(/^Works/, 'It works')]).map((line) => <Text as="div" key={line} size="footnote" tone="secondary">{line}</Text>)}
          </span>
          {card ? (
            <button className="room-action ink press" disabled={made.busy} onClick={() => void made.retry()}>{made.busy ? 'Trying…' : 'Try again'}</button>
          ) : (
            <button className="room-action ink press" onClick={() => { window.kith.app.copy(waiting!.link); made.finishLink() }}>Copy link</button>
          )}
          <IconButton title="Close" icon="xmark" disabled={card !== null && made.busy} onClick={() => (card ? made.dismiss() : made.finishLink())} />
        </div>
      ) : null}
      <Sheet open={made.showingLink && made.invite !== null} onClose={() => made.closeLink()} width={380}>
        {made.invite ? (
          <SheetPage>
            <ModalHeader title="Invite ready" />
            <InviteLinkCard invite={made.invite} joins={linkJoins(group.name, roomParts(group.members, (id) => store.bots.get(id), () => 'Bot').agents)} onCopied={() => made.finishLink()} />
          </SheetPage>
        ) : null}
      </Sheet>
    </>
  )
}
