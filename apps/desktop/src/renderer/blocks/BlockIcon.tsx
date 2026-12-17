import { createElement } from 'react'
import * as L from 'lucide'
import type { Icon } from '../../shared/blocks-contract.gen.ts'

type Node = L.IconNode

/** The contract's 24 icon names on the app's own Lucide set (the one icon-fallbacks.ts draws). None is a lock, shield or key. */
const ICONS: Record<Icon, Node> = {
  doc: L.FileText,
  topic: L.MessageSquare,
  check: L.CircleCheck,
  alert: L.TriangleAlert,
  calendar: L.Calendar,
  clock: L.Clock,
  person: L.User,
  people: L.Users,
  place: L.MapPin,
  flight: L.Plane,
  train: L.TrainFront,
  car: L.Car,
  cart: L.ShoppingCart,
  money: L.Banknote,
  chart: L.ChartColumn,
  code: L.Code,
  bug: L.Bug,
  package: L.Package,
  mail: L.Mail,
  phone: L.Phone,
  photo: L.Image,
  video: L.Clapperboard,
  link: L.Link,
  flag: L.Flag,
  open: L.CircleDashed,
}

/** UI marks the blocks draw themselves (not a block's `icon` field). */
const MARKS = { play: L.Play, up: L.ArrowUpRight, check: L.Check, chevron: L.ChevronRight, down: L.ChevronDown, upChevron: L.ChevronUp, updown: L.ChevronsUpDown, refresh: L.RotateCw } as const

export type Mark = keyof typeof MARKS

const camel = (k: string) => k.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())

function Svg({ node, size, weight = 2, fill }: { node: Node; size: number; weight?: number; fill?: boolean }) {
  const px = `calc(${size}px * var(--scale))`
  return (
    <svg
      aria-hidden
      viewBox="0 0 24 24"
      fill={fill ? 'currentColor' : 'none'}
      stroke="currentColor"
      strokeWidth={weight}
      strokeLinecap="round"
      strokeLinejoin="round"
      style={{ width: px, height: px, flex: 'none' }}
    >
      {node.map(([tag, attrs], i) =>
        createElement(tag, { key: i, ...Object.fromEntries(Object.entries(attrs).filter(([, v]) => v !== undefined).map(([k, v]) => [camel(k), v])) }),
      )}
    </svg>
  )
}

/** A lead's symbol; a name this app doesn't know draws nothing (the caller leaves the tile out). */
export function BlockIcon({ name, size = 15 }: { name: Icon | 'unknown'; size?: number }) {
  const node = name === 'unknown' ? undefined : ICONS[name]
  return node ? <Svg node={node} size={size} weight={2} /> : null
}

export const hasIcon = (name: Icon | 'unknown' | null | undefined): name is Icon => !!name && name !== 'unknown' && name in ICONS

export function BlockMark({ mark, size, fill }: { mark: Mark; size: number; fill?: boolean }) {
  return <Svg node={MARKS[mark]} size={size} weight={mark === 'play' ? 0 : 2.25} fill={fill} />
}
