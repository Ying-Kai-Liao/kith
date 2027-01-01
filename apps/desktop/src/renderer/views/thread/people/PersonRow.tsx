import type { ReactNode } from 'react'
import { FaceButton, type FaceView } from './ProfileCard'
import './people-chat.css'

/** One person in a group's members: face (opens their card), name, role, and what can be done. */
export function PersonRow({ face, name, role, you = false, title, children }: {
  face: FaceView
  name: string
  role: string
  you?: boolean
  title?: string
  /** A trailing button; a `.on-hover` one shows on hover or focus. */
  children?: ReactNode
}) {
  return (
    <div className="person-row" title={title}>
      <FaceButton face={face} name={name} role={role} size={36} />
      <span className="person-row-text">
        <span className="person-row-name">{name}{you && name !== 'You' ? <i> (you)</i> : null}</span>
        <span className="person-row-role">{role}</span>
      </span>
      {children}
    </div>
  )
}
