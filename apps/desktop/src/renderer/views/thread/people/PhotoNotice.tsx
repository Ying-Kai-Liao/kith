// "Everyone in your groups now sees your photo": one quiet line in a group, told once per account on this device. Not a
// message: nothing is stored in the chat, sent, or counted as unread. `lib/photo-notice` holds the rule.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { isGroup } from '@shared/models'
import { PersonFace } from '../../../components/kith/PersonFace'
import { Sheet } from '../../../components/Overlay'
import { claim, PHOTO_TOLD, photoHere } from '../../../lib/photo-notice'
import { useModel } from '../../../lib/observable'
import { useAccount } from '../../../store/account'
import { useStore } from '../../../store/context'
import { namePrompt } from '../../../store/name-gate'
import { peopleFor } from '../../../store/people-store'
import { roomPeopleFor } from '../../../store/room-people-store'
import { ProfileImagePicker } from '../../settings/ProfileImagePicker'
import './people-chat.css'

/** How long the line must be on screen to count as told. */
const SEEN_MS = 1000

export interface PhotoNotice {
  /** See `noticeIndex`: null keeps the line under the newest message, until it has been seen. */
  after: number | null
  face: { seed: string; name: string | null; src: string | null }
  seen: () => void
  change: () => void
}

/**
 * The line of the open chat, or null. Held by the chat's view, so it lasts until the chat is left, through a topic's room
 * and back. The `picker` outlives the line, so a change of photo never closes its own picker.
 */
export function usePhotoNotice(botId: string): { line: PhotoNotice | null; picker: { open: boolean; close: () => void } } {
  const store = useStore()
  const account = useAccount()
  const bot = store.bots.get(botId)
  const people = useModel(peopleFor(store))
  const seats = useModel(roomPeopleFor(store, botId))
  const user = account.user
  const here =
    !bot || !isGroup(bot)
      ? 'no'
      : photoHere({
          hasPhoto: !!user?.hasImage,
          online: store.connection.kind === 'online',
          room: store.myRooms.get(botId),
          roomsLive: store.myRoomsRead,
          owner:
            people.supported === true && seats.enabled !== null
              ? { ownerPhoto: people.ownerPhoto, others: seats.enabled && seats.stays.some((s) => (s.leftGen ?? null) === null) }
              : null,
          isOwner: store.isOwner,
        })
  const userId = user?.userId ?? null

  /** The account the line is up for. */
  const [held, setHeld] = useState<string | null>(null)
  const [after, setAfter] = useState<number | null>(null)
  const [picking, setPicking] = useState(false)
  /** This chat's claim: one window shows the line at a time. */
  const holding = useRef<ReturnType<typeof claim> | null>(null)
  const drop = useCallback(() => {
    void holding.current?.then((release) => release?.())
    holding.current = null
    setHeld(null)
  }, [])

  useEffect(() => {
    if (holding.current || here !== 'yes' || !userId || namePrompt.wasToldPhoto(userId)) return
    const mine = claim(PHOTO_TOLD + userId)
    holding.current = mine
    void mine.then((release) => {
      if (holding.current !== mine) return
      // Another window holds it, or told it while this one asked.
      if (!release || namePrompt.wasToldPhoto(userId)) {
        release?.()
        holding.current = null
        return
      }
      setAfter(null)
      setHeld(userId)
    })
  }, [here, userId, held])
  // The photo stopped showing, or another account is signed in. Once counted, `wasToldPhoto` keeps it from returning.
  useEffect(() => {
    if (holding.current && (here === 'no' || (held !== null && held !== userId))) drop()
  }, [here, userId, held, drop])
  useEffect(() => drop, [botId, drop])

  const seen = useCallback(() => {
    if (!held) return
    namePrompt.tellPhoto(held)
    // From here the line stays where it is, and what arrives goes under it.
    const newest = store.allEntries(botId).reduce((at, e) => Math.max(at, e.createdAt), 0)
    setAfter((was) => was ?? (newest || Date.now()))
  }, [held, store, botId])
  const change = useCallback(() => setPicking(true), [])
  const close = useCallback(() => setPicking(false), [])

  const up = held !== null && held === userId && here !== 'no'
  const name = user?.name ?? null
  const src = user?.avatarURL ?? null
  const line = useMemo(() => (up ? { after, face: { seed: held, name, src }, seen, change } : null), [up, after, held, name, src, seen, change])
  return { line, picker: { open: picking, close } }
}

export function PhotoNoticeLine({ notice }: { notice: PhotoNotice }) {
  const el = useRef<HTMLDivElement>(null)
  const { seen } = notice
  // Counts after a second with the window visible and the whole line clear of the floating header and composer.
  useEffect(() => {
    const line = el.current
    const scroller = line?.closest('.transcript')
    if (!line || !scroller) return
    const covered = (name: string) => parseInt(getComputedStyle(line).getPropertyValue(name), 10) || 0
    let inView = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const update = () => {
      if (inView && document.visibilityState === 'visible') timer ??= setTimeout(seen, SEEN_MS)
      else {
        clearTimeout(timer)
        timer = undefined
      }
    }
    // The words and the button, not the wrapper's gap above them.
    const observer = new IntersectionObserver(
      ([entry]) => {
        inView = entry!.intersectionRatio >= 0.99
        update()
      },
      { root: scroller, rootMargin: `-${covered('--hdr-h')}px 0px -${covered('--composer-height')}px 0px`, threshold: [0, 0.99] },
    )
    observer.observe(line.firstElementChild!)
    document.addEventListener('visibilitychange', update)
    return () => {
      observer.disconnect()
      document.removeEventListener('visibilitychange', update)
      clearTimeout(timer)
    }
  }, [seen])
  return (
    <div className="photo-notice" ref={el}>
      <p>
        <span className="photo-notice-words">
          <PersonFace seed={notice.face.seed} name={notice.face.name} src={notice.face.src} size={20} />
          <span>Everyone in your groups now sees your photo</span>
        </span>
        <button
          type="button"
          className="photo-notice-change press"
          onClick={() => {
            // Pressing it is seeing it, however soon.
            seen()
            notice.change()
          }}
        >
          Change photo
        </button>
      </p>
    </div>
  )
}

export function PhotoNoticePicker({ open, close }: { open: boolean; close: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={close} width={420} dismissOnDim>
      <ProfileImagePicker onClose={close} />
    </Sheet>
  )
}
