import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Button } from '../components/Controls'
import { Icon } from '../components/Icon'
import { PersonFace } from '../components/kith/PersonFace'
import { Dialog } from '../components/Overlay'
import { useModel } from '../lib/observable'
import { levelMeaningFor, levelName, openedLine, ownerCardLine, receiverCardLine, askingLine, cardStopped, type ShareCard } from '../../shared/people-share.ts'
import { calledName, sentenceName } from '../../shared/person-name.ts'
import { AgentFace } from '../views/people/AgentFace'
import { useContactSeed } from './contact-seed.ts'
import type { PersonChat } from './person-chat.ts'
import type { ShareOpener } from './share-open.ts'
import {
  COUNTER_FROM, ENCRYPTED_LINE, NO_BOX_LINE, OLDER_LINE, STORAGE_LINE, canRemove, canSend, composerMode, counterText, deleteChatMessage,
  nameOf, removeChatDialog, rowTime, threadEntries, type Caption,
} from './person-chat-view.ts'

/** The "People" section (spec 2.3) and the person chat (spec 3-4) of the web client. Copy comes from designer's spec. */

const SYNC_EVERY_MS = 30_000

/** Collects on load, on focus and on an interval; one run at a time (the model joins a call made during a run). */
export function usePersonChatSync(chat: PersonChat | null) {
  useEffect(() => {
    if (!chat) return
    const run = () => void chat.sync().catch(() => {})
    run()
    const timer = setInterval(() => document.visibilityState === 'visible' && run(), SYNC_EVERY_MS)
    const onVisible = () => document.visibilityState === 'visible' && run()
    addEventListener('focus', run)
    addEventListener('online', run)
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      clearInterval(timer)
      removeEventListener('focus', run)
      removeEventListener('online', run)
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [chat])
}

/** Hidden until `listContacts` has answered with someone to talk to. Without X25519 the section only says where to chat. */
export function PeopleSection({ chat, selected, onOpen }: { chat: PersonChat; selected: string | null; onOpen: (contactId: string) => void }) {
  useModel(chat)
  const seedOf = useContactSeed()
  if (!chat.visible) return null
  const now = Date.now()
  return (
    <section className="web-computer web-people" aria-label="People" data-section="people">
      <div className="web-computer-head">
        <span className="web-computer-name">People</span>
      </div>
      {!chat.hasBox ? (
        <p className="web-fine web-pad" data-screen="no-box">{NO_BOX_LINE}</p>
      ) : (
        chat.rows().map((row) => (
          <button key={row.contactId} className={`web-chat web-person ${selected === row.contactId ? 'selected' : ''}`} onClick={() => onOpen(row.contactId)}>
            <PersonFace seed={seedOf(chat.contact(row.contactId)?.other.userId ?? row.contactId)} name={row.name} />
            <span className="web-person-text" style={{ opacity: row.removed ? 0.6 : 1 }}>
              <span className={`web-person-name ${row.unread ? 'unread' : ''}`}>{row.name}</span>
              <span className={`web-person-line ${row.failed ? 'failed' : ''} ${row.unread ? 'unread' : ''}`}>
                {row.failed ? <Icon name="exclamationmark.circle.fill" size={13} color="var(--danger)" /> : null}
                {row.line}
              </span>
            </span>
            <span className="web-person-side">
              {row.ts ? <span className="web-fine">{rowTime(row.ts, now)}</span> : null}
              {row.unread ? <span className="web-badge" aria-label={`${row.unread} unread`}>{row.unread}</span> : null}
            </span>
          </button>
        ))
      )}
    </section>
  )
}

function CaptionLine({ caption, onRetry }: { caption: Caption; onRetry: () => void }) {
  if (caption.kind === 'sending') return <span className="web-pc-caption late">Sending…</span>
  if (caption.kind === 'waiting') return <span className="web-pc-caption">Waiting for a connection</span>
  if (caption.kind === 'sent') return <span className="web-pc-caption">Sent</span>
  return caption.retry ? (
    <button className="web-pc-caption failed" onClick={onRetry}>{caption.text}</button>
  ) : (
    <span className="web-pc-caption failed">{caption.text}</span>
  )
}

/** One share in the chat: the owner's solid card with who opened it, or the receiver's card with Open. Words from the designer's board. */
export function ShareCardView({ card, mine, name, opener, now }: { card: ShareCard; mine: boolean; name: string; opener: ShareOpener | null; now: number }) {
  useModel(opener)
  const called = calledName(name)
  const stopped = cardStopped(card)
  const state = opener?.state(card.card) ?? { kind: 'idle' as const }
  const live = card.agents.filter((a) => !a.stopped)
  if (mine) {
    return (
      <div className="web-share-card mine" data-card={card.card} data-screen="share-card-owner">
        {card.agents.map((a) => (
          <div key={a.agent} className="web-share-head">
            <AgentFace agent={a.agent} size={32} />
            <p className="web-share-title">{a.name}{a.stopped ? null : <span className="web-share-level">{levelName(a.level)}</span>}</p>
          </div>
        ))}
        <p className="web-fine">{stopped ? ownerCardLine(card) : `Shared with ${called}`}</p>
        {card.openedAt !== null && !stopped ? <p className="web-fine">{openedLine(sentenceName(called), rowTime(card.openedAt, now))}</p> : null}
      </div>
    )
  }
  const first = live[0] ?? card.agents[0]
  return (
    <div className={`web-share-card ${stopped ? 'stopped' : ''}`} data-card={card.card} data-screen="share-card-receiver">
      <div className="web-share-head">
        {first ? <AgentFace agent={first.agent} size={36} /> : null}
        <p className="web-share-title">{receiverCardLine(sentenceName(called), card)}</p>
      </div>
      {live.map((a) => (
        <div key={a.agent} className="web-share-agent">
          {a.line ? <span className="web-fine">{a.line}</span> : null}
          <span className="web-share-levelrow">
            <span className="web-share-level">{levelName(a.level)}</span>
            <span className="web-fine">{levelMeaningFor(a.level, called)}</span>
          </span>
        </div>
      ))}
      {stopped ? null : (
        <div className="web-share-actions">
          <button className="web-share-open" onClick={() => void opener?.open(card, called)} disabled={!opener || state.kind === 'opening'}>
            {state.kind === 'opening' ? 'Opening…' : `Open ${first?.name ?? ''}`.trim()}
          </button>
          {state.kind === 'asking' ? <span className="web-fine" role="status">{askingLine(called)}</span> : null}
          {state.kind === 'failed' ? <span className="web-error" role="alert">{state.text}</span> : null}
        </div>
      )}
    </div>
  )
}

export function PersonChatView({ chat, contactId, opener = null }: { chat: PersonChat; contactId: string; opener?: ShareOpener | null }) {
  useModel(chat)
  const c = chat.contact(contactId)
  const [draft, setDraft] = useState(() => chat.draft(contactId))
  const [sheet, setSheet] = useState<string | null>(null)
  const [confirm, setConfirm] = useState<'delete' | 'remove' | null>(null)
  const [error, setError] = useState<string | null>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const items = chat.thread(contactId)
  const seedOf = useContactSeed()

  useEffect(() => void chat.markRead(contactId), [chat, contactId, items.length])
  // Opens at the newest message and follows new ones.
  useLayoutEffect(() => {
    const el = scroller.current
    if (el) el.scrollTop = el.scrollHeight
  }, [contactId, items.length])
  // The draft is per chat, kept on this device.
  useEffect(() => {
    const t = setTimeout(() => void chat.setDraft(contactId, draft), 400)
    return () => clearTimeout(t)
  }, [chat, contactId, draft])

  if (!c) return null
  const name = nameOf(c)
  const called = calledName(name)
  const remove = removeChatDialog(c)
  const mode = composerMode(c)
  const entries = threadEntries(items, c, Date.now(), chat.me)
  const empty = !entries.some((e) => e.kind === 'message')

  const submit = () => {
    if (!canSend(draft)) return
    const text = draft
    setDraft('')
    void chat.setDraft(contactId, '')
    void chat.send(contactId, text)
  }
  const failed = sheet ? chat.thread(contactId).find((i) => i.msgId === sheet) : null

  return (
    <div className="web-pc" data-screen="person-chat" data-contact={contactId}>
      <header className="web-pc-head">
        <PersonFace seed={seedOf(c.other.userId)} name={name} size={30} />
        <span className="web-pc-name">{name}</span>
        {canRemove(c) ? <button className="web-new" onClick={() => setConfirm('remove')}>Remove</button> : null}
      </header>
      <div className="web-pc-thread" ref={scroller}>
        {items.length > 0 ? <p className="web-pc-system">{OLDER_LINE}</p> : null}
        {empty ? (
          <div className="web-pc-empty">
            <PersonFace seed={seedOf(c.other.userId)} name={name} size={64} />
            <p className="web-pc-empty-title">You and {called} haven&apos;t talked in Kith yet</p>
            <p className="web-fine">{ENCRYPTED_LINE}</p>
            <p className="web-fine">{STORAGE_LINE}</p>
          </div>
        ) : null}
        {entries.map((e) =>
          e.kind === 'day' ? (
            <p key={e.key} className="web-pc-day">{e.label}</p>
          ) : e.kind === 'system' ? (
            <p key={e.key} className="web-pc-system">{e.text}</p>
          ) : e.kind === 'card' ? (
            <ShareCardView key={e.key} card={e.card} mine={e.mine} name={name} opener={opener} now={Date.now()} />
          ) : (
            <div key={e.key} className={`web-pc-row ${e.message.mine ? 'mine' : 'theirs'} ${e.tight ? 'tight' : ''}`}>
              <div className="web-pc-line">
                {e.caption?.kind === 'failed' ? <Icon name="exclamationmark.circle.fill" size={20} color="var(--danger)" /> : null}
                <button
                  className={`web-pc-bubble ${e.message.state === 'sending' || e.message.state === 'waiting' ? 'pending' : ''}`}
                  onClick={() => e.message.state === 'failed' && setSheet(e.message.msgId)}
                  disabled={e.message.state !== 'failed'}
                >
                  {e.message.text}
                </button>
              </div>
              {e.caption ? <CaptionLine caption={e.caption} onRetry={() => setSheet(e.message.msgId)} /> : null}
            </div>
          ),
        )}
      </div>
      {mode.kind === 'compose' && chat.hasBox ? (
        <form className="web-pc-composer" onSubmit={(ev) => { ev.preventDefault(); submit() }}>
          <textarea
            value={draft}
            rows={1}
            placeholder={`Message ${called}`}
            aria-label={`Message ${called}`}
            onChange={(ev) => setDraft(ev.target.value)}
            onKeyDown={(ev) => {
              // Enter sends, Shift+Enter is a new line (spec 3.3).
              if (ev.key === 'Enter' && !ev.shiftKey && !ev.nativeEvent.isComposing) {
                ev.preventDefault()
                submit()
              }
            }}
          />
          {draft.length >= COUNTER_FROM ? <span className="web-fine web-pc-counter">{counterText(draft.length)}</span> : null}
          <button type="submit" className="web-pc-send" disabled={!canSend(draft)} aria-label="Send">
            <Icon name="arrow.up" size={16} weight="semibold" />
          </button>
        </form>
      ) : mode.kind === 'compose' ? (
        <p className="web-pc-bar">{NO_BOX_LINE}</p>
      ) : (
        <div className="web-pc-bar" data-composer={mode.kind}>
          <span>{mode.text}</span>
          {mode.kind === 'readOnly' ? <Button kind="secondary" onClick={() => setConfirm('delete')}>Delete</Button> : null}
          {mode.kind === 'removedByMe' ? <Button kind="secondary" onClick={() => setConfirm('delete')}>Delete</Button> : null}
        </div>
      )}
      {error ? <p className="web-error web-pad" role="alert">{error}</p> : null}
      <Dialog
        open={failed !== null && failed !== undefined}
        title="Not sent"
        actions={[
          ...(failed && 'failure' in failed && failed.failure !== 'removed' ? [{ title: 'Try Again', action: () => void chat.tryAgain(contactId, sheet!) }] : []),
          { title: 'Delete', destructive: true, action: () => void chat.deleteMessage(contactId, sheet!) },
        ]}
        onClose={() => setSheet(null)}
      />
      <Dialog
        open={confirm === 'delete'}
        title="Delete this chat?"
        message={deleteChatMessage(c)}
        actions={[{ title: 'Delete', destructive: true, action: () => void chat.deleteChat(contactId) }]}
        onClose={() => setConfirm(null)}
      />
      <Dialog
        open={confirm === 'remove'}
        title={remove.title}
        message={remove.message}
        actions={[
          {
            title: 'Remove',
            destructive: true,
            action: () =>
              void chat.end(contactId).then((r) => setError(r === 'ok' ? null : r === 'stale' ? 'Something changed. Try again.' : remove.failed)),
          },
        ]}
        onClose={() => setConfirm(null)}
      />
    </div>
  )
}
