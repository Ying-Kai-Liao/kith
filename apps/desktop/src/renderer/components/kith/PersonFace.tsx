import type { CSSProperties } from 'react'
import skyImage from '../../assets/sky/sky-header-day.webp'
import { faceLetter, letterInk, skyOf } from './person-face.ts'
import './person-face.css'

/** A person's face wherever they appear: their photo when there is one, else the sky with a letter. */
export function PersonFace({ seed, sky, name, src, size = 36, className }: {
  /** The person's key (`owner` for the owner): picks the sky. */
  seed: string
  /** The host's colour number for them, over the seed. */
  sky?: number | null
  /** Null draws no letter. */
  name: string | null
  src?: string | null
  size?: number
  className?: string
}) {
  const look = skyOf(seed, sky)
  const style = {
    '--pf-size': `${size}px`,
    '--pf-top': look.top,
    '--pf-bottom': look.bottom,
    '--pf-zoom': `${look.zoom * 100}%`,
    '--pf-x': `${look.x}%`,
    '--pf-y': `${look.y}%`,
    // Half strength, so the letter stays readable.
    '--pf-cloud': look.cloud / 200,
    '--pf-ink': letterInk(look),
    '--pf-art': `url("${skyImage}")`,
  } as CSSProperties
  return (
    <span className={className ? `person-face ${className}` : 'person-face'} style={style} aria-hidden>
      {src ? <img src={src} alt="" draggable={false} /> : <span className="person-face-letter">{faceLetter(name)}</span>}
    </span>
  )
}
