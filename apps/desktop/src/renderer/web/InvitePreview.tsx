import { useEffect, useState, type MouseEvent } from 'react'
import type { InviteLink } from '@shared/invite'
import type { InvitePreviewResult } from '@shared/invite-preview'
import { OWNER_LABEL, ownerName } from '@shared/person-name'
import { Button } from '../components/Controls'
import { Icon } from '../components/Icon'
import { GET_APP_URL, groupSeesLine, invitePageLink, itemTag, loadPreview, previewView, trustLine } from './invite-preview-logic'
import { photosOn } from '../lib/name-words'
import { webSession } from './session'
import './invite-preview.css'

/** The invite's preview: undefined while it loads, null when there is none to show. */
export function useInvitePreview(link: InviteLink | null | undefined): InvitePreviewResult | null | undefined {
  const key = link ? `${link.computerId}/${link.inviteId}` : ''
  // Kept with its ids, so a late answer for one invite is never drawn for the next.
  const [got, setGot] = useState<{ key: string; result: InvitePreviewResult | null }>()
  useEffect(() => {
    if (!link) return
    let live = true
    void loadPreview(() => webSession.invitePreview(link)).then((result) => live && setGot({ key, result }))
    return () => void (live = false)
    // The link is identified by its ids; the token never changes under them.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
  if (!link) return null
  return got?.key === key ? got.result : undefined
}

/** What the invite opens: the outcome first, then the choice between the app (primary) and this browser (the backup). */
export function InvitePreviewCard({ link, appLink, onContinue }: { link: InviteLink | null | undefined; appLink?: string; onContinue?: () => void }) {
  const result = useInvitePreview(link)
  const view = result === undefined ? null : previewView(result)
  // The invite would be lost on the way to the app, so it goes to the clipboard first; a refused clipboard doesn't stop the link.
  const getApp = (e: MouseEvent) => {
    if (!link) return
    e.preventDefault()
    const go = () => location.assign(GET_APP_URL)
    try {
      void navigator.clipboard.writeText(invitePageLink(link)).then(go, go)
    } catch {
      go()
    }
  }
  return (
    <div className="web-preview" data-screen="invite-preview" data-state={view?.kind ?? 'loading'}>
      {!view ? (
        <div className="web-skeleton" aria-busy="true" aria-label="Loading your invite">
          <span />
          <span />
          <span />
        </div>
      ) : view.kind === 'ready' ? (
        <>
          <h1 className="web-title">{ownerName(view.preview.ownerName) ?? 'The owner'} invited you</h1>
          {view.preview.note ? <p className="web-preview-note">{view.preview.note}</p> : null}
          <ul className="web-preview-items">
            {view.preview.items.map((item, n) => (
              <li key={n} data-kind={item.kind}>
                <Icon name={item.kind === 'group' ? 'person.2' : 'person.crop.circle'} size={18} color="var(--secondary)" />
                <span className="web-preview-name">
                  {item.name} <span className="web-fine">{itemTag(item)}</span>
                </span>
                <span className="web-fine">{item.line}</span>
              </li>
            ))}
          </ul>
          {view.preview.items.some((i) => i.kind === 'group') ? <p className="web-fine">{groupSeesLine(view.preview.items, photosOn(view.preview))}</p> : null}
          <p className="web-fine">{trustLine(ownerName(view.preview.ownerName) ?? OWNER_LABEL)}</p>
        </>
      ) : (
        <>
          <h1 className="web-title">You&apos;ve been invited to a computer on Kith</h1>
          {view.kind === 'gone' ? (
            <>
              <p className="web-text">{view.sentence}</p>
              {view.again ? <p className="web-fine">{view.again}</p> : null}
            </>
          ) : null}
        </>
      )}
      <div className="web-buttons">
        {appLink ? (
          <a className="web-preview-primary" href={appLink} data-action="open-app">
            Open in Kith app
          </a>
        ) : null}
        {onContinue ? (
          <Button kind="secondary" className="web-wide" onClick={onContinue}>
            Continue in browser
          </Button>
        ) : null}
      </div>
      <p className="web-fine">
        Don&apos;t have it? <a href={GET_APP_URL} data-action="get-app" onClick={getApp}>Get the app</a>
      </p>
    </div>
  )
}
