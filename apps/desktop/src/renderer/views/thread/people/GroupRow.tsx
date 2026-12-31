import type { ReactNode } from 'react'
import './people-chat.css'

/** A message in a group with people: the face beside the first of a run, then name and time on one line. */
export function GroupRow({ face, name, agent = false, after, time, className, children }: {
  /** Shown on the first message of a run; the column stays for the rest. */
  face: ReactNode
  /** Null for a later message of a run. */
  name: string | null
  agent?: boolean
  /** Between the name and the time: a tag. */
  after?: ReactNode
  time?: string
  className: string
  children: ReactNode
}) {
  return (
    <div className={`group-msg ${className}`}>
      <div className="group-msg-face">{name === null ? null : face}</div>
      <div className="group-msg-col">
        {name === null ? null : (
          <div className="group-msg-head">
            <b className={agent ? 'agent' : undefined}>{name}</b>
            {after}
            {time ? <time>{time}</time> : null}
          </div>
        )}
        {children}
      </div>
    </div>
  )
}
