import { useEffect, useState } from 'react'
import { paths } from '@shared/cloud-contract.gen'
import type { InviteLink } from '@shared/invite'
import type { InvitePreviewContent } from '@shared/invite-preview'
import { ownerName } from '@shared/person-name'
import { Sheet } from '../../components/Overlay'
import { useModel, useModels } from '../../lib/observable'
import { useAccount } from '../../store/account'
import { useApp } from '../../store/context'
import { inviteJoin } from '../../store/invite-join'
import { namePrompt } from '../../store/name-gate'
import { useRelayMacs } from '../../store/relay-macs'
import { fetchInvitePreview, loadPreview } from '../../web/invite-preview-logic'
import { NameForm, type NamePlace } from './NameForm'

/**
 * What the invite says it is for. Read through the app's own cloud call (the public preview route), so it works from
 * the Mac as from the browser; a preview that can't be read only makes the words general.
 */
function useInvitePlace(link: InviteLink | null, cloudURL: string | null): NamePlace {
  const [got, setGot] = useState<{ id: string; preview: InvitePreviewContent | null }>()
  const id = link ? `${link.computerId}/${link.inviteId}` : ''
  useEffect(() => {
    if (!link || !cloudURL) return
    let live = true
    const get = (async () => {
      const res = await window.kith.cloud.request('GET', paths.invitePreview(encodeURIComponent(link.computerId), encodeURIComponent(link.inviteId)), undefined, false)
      return { ok: res.ok, json: async () => (res.ok ? res.value : null) } as Response
    }) as typeof fetch
    void loadPreview(() => fetchInvitePreview(cloudURL, link, get)).then((r) => live && setGot({ id, preview: r?.preview ?? null }))
    return () => void (live = false)
    // The link is identified by its ids.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, cloudURL])
  const preview = got?.id === id ? got.preview : null
  return { owner: ownerName(preview?.ownerName), room: preview?.items.find((i) => i.kind === 'group')?.name ?? null }
}

/** Both dialogs, mounted once per window: the join's (required) and the later one (skippable). */
export function NameDialogs() {
  const app = useApp()
  const account = useAccount()
  const macs = useRelayMacs(app)
  const prompt = useModel(namePrompt)
  const join = useModel(inviteJoin)
  useModels([...app.stores.values()])
  const user = account.user
  const waiting = prompt.join
  const place = useInvitePlace(waiting?.link ?? null, account.cloudURL)

  // Already in someone's computer and still nameless. Only the account's own name decides: the host's list lags behind
  // a save, and asking from it would ask again.
  const joinedWithout = !!user && !user.name && !prompt.isSkipped(user.userId) && join.link === null && macs.computers.some((c) => c.role === 'member')
  const room = [...app.stores.values()].flatMap((s) => [...s.myRooms.values()])[0]
  const skip = () => user && namePrompt.skip(user.userId)
  const candidate = joinedWithout ? user.userId : null
  useEffect(() => {
    if (candidate) void namePrompt.check(candidate)
  }, [candidate])

  return (
    <>
      <Sheet className="name-sheet" open={!!waiting && !!user} onClose={() => inviteJoin.dismiss()} width={380}>
        <NameForm place={place} action={place.room ? `Join ${place.room}` : 'Join'} />
      </Sheet>
      <Sheet className="name-sheet" open={!waiting && joinedWithout && prompt.nameless === user?.userId} onClose={skip} width={380}>
        <NameForm place={{ owner: ownerName(room?.ownerName), room: room?.name ?? null }} action="Save" onSkip={skip} />
      </Sheet>
    </>
  )
}
