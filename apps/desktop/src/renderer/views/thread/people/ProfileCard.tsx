import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { PersonFace } from '../../../components/kith/PersonFace'
import { useEscape } from '../../../components/Overlay'
import './people-chat.css'

export interface FaceView {
  seed: string
  sky?: number | null
  /** Null draws no letter. */
  name: string | null
  src: string | null
}

const WIDTH = 240
const HEIGHT = 200

/** A person's face that opens their card: photo, name and role in this group, nothing else. */
export function FaceButton({ face, name, role, size, className }: {
  face: FaceView
  name: string
  role: string
  size: number
  className?: string
}) {
  const [at, setAt] = useState<DOMRect | null>(null)
  const button = useRef<HTMLButtonElement>(null)
  return (
    <>
      <button ref={button} type="button" className={className ? `face-button ${className}` : 'face-button'} aria-label={`${name}, show profile`} aria-haspopup="dialog" aria-expanded={!!at}
        onClick={(e) => { e.stopPropagation(); setAt(e.currentTarget.getBoundingClientRect()) }}>
        <PersonFace {...face} size={size} />
      </button>
      {at ? <ProfileCard face={face} name={name} role={role} at={at} close={() => { setAt(null); button.current?.focus() }} /> : null}
    </>
  )
}

/** Beside the face it came from, on whichever side has room. */
export function cardPlacement(at: { left: number; right: number; top: number }, view: { width: number; height: number }) {
  const right = at.right + 10
  const left = right + WIDTH + 8 <= view.width ? right : at.left - 10 - WIDTH
  return { left: Math.max(8, Math.min(left, view.width - WIDTH - 8)), top: Math.max(8, Math.min(at.top, view.height - HEIGHT - 8)) }
}

function ProfileCard({ face, name, role, at, close }: { face: FaceView; name: string; role: string; at: DOMRect; close: () => void }) {
  const card = useRef<HTMLDivElement>(null)
  useEscape(true, close)
  useLayoutEffect(() => card.current?.focus(), [])
  return createPortal(
    <div className="profile-card-layer" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div ref={card} className="profile-card" role="dialog" aria-label={name} tabIndex={-1} style={cardPlacement(at, { width: window.innerWidth, height: window.innerHeight })}
        // The card holds nothing to tab to; leaving it closes it.
        onKeyDown={(e) => { if (e.key === 'Tab') { e.preventDefault(); close() } }}>
        <PersonFace {...face} size={96} />
        <b>{name}</b>
        <small>{role}</small>
      </div>
    </div>,
    document.body,
  )
}
