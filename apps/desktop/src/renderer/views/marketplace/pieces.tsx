import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { IconButton } from '../../components/Controls'
import { Sheet, usePresence } from '../../components/Overlay'
import { Icon } from '../../components/Icon'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { subtitleCandidates } from './composio-models'
import './marketplace.css'

// Building blocks the Marketplace's screens share (kit MarketplaceView.swift "Pieces").

export function MarketSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="market-section">
      <Text as="div" size="headline" tone="text" className="market-section-title">{title}</Text>
      {children}
    </section>
  )
}

/** Two columns on wide screens, one on a narrow one. */
export function ItemGrid({ children }: { children: ReactNode }) {
  return <div className="item-grid">{children}</div>
}

export function MarketRow({ title, subtitle, description, lead, added, busy = false, addLabel = 'Add', icon, onAdd, onOpen }: {
  title: string
  subtitle?: string
  /** A description the row cuts to a phrase that fits (see `ItemRow`). */
  description?: string | null
  lead?: string
  added: boolean
  busy?: boolean
  addLabel?: string
  icon: ReactNode
  onAdd: () => void
  /** The whole row opens the item's details; without it the row does what its button does. */
  onOpen?: () => void
}) {
  return (
    <ItemRow
      title={title}
      subtitle={subtitle}
      description={description}
      lead={lead}
      icon={icon}
      onOpen={onOpen ?? (added || busy ? undefined : onAdd)}
      trailing={busy ? (
        <HStack as="span" align="stretch" justify="center" className="market-row-status">
          <ThinkingOrb size={18} color="var(--secondary)" />
        </HStack>
      ) : added ? (
        <HStack as="span" align="stretch" justify="center" className="market-row-status market-row-added" aria-label="Added" title="Added">
          <Icon name="checkmark" size={11} weight="semibold" />
        </HStack>
      ) : (
        <button
          className="capsule-action"
          onClick={(e) => {
            e.stopPropagation()
            onAdd()
          }}
        >
          {addLabel}
        </button>
      )}
    />
  )
}

/** An `ItemGrid` row: icon, title and subtitle, then `trailing`; `onOpen` makes the whole row a button. */
export function ItemRow({ title, subtitle, description, lead, warning = false, icon, trailing, onOpen }: {
  title: string
  /** A status line ("Signed out"), shown as it is. */
  subtitle?: string
  /** A description, shown as the longest whole phrase that fits one line, or not at all. */
  description?: string | null
  /** Text before the phrase ("On Kai · "), kept when the phrase is dropped. */
  lead?: string
  /** The subtitle is a warning ("Signed out"). */
  warning?: boolean
  icon: ReactNode
  /** Buttons here stop the click so it doesn't also open the row. */
  trailing?: ReactNode
  onOpen?: () => void
}) {
  return (
    <div
      className={`market-row ${onOpen ? 'openable' : ''}`}
      role={onOpen ? 'button' : undefined}
      tabIndex={onOpen ? 0 : undefined}
      onClick={onOpen}
      onKeyDown={(e) => {
        if (onOpen && e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) {
          e.preventDefault()
          onOpen()
        }
      }}
    >
      <div className="market-row-icon">{icon}</div>
      <VStack grow>
        <Text size="body" weight="medium" tone="text" truncate title={title}>{title}</Text>
        {subtitle !== undefined ? (
          subtitle ? <Text size="subheadline" tone={warning ? undefined : 'secondary'} truncate title={subtitle} className={warning ? 'market-row-warning market-row-subtitle' : 'market-row-subtitle'}>{subtitle}</Text> : null
        ) : (
          <FittedSubtitle description={description} lead={lead} />
        )}
      </VStack>
      {trailing}
    </div>
  )
}

/**
 * One line of a description that is a whole phrase or nothing: the first of `subtitleCandidates` (after `lead`) that
 * fits the row's width, measured with the line's own font. No ellipsis; with nothing to show the title stands alone.
 */
function FittedSubtitle({ description, lead = '' }: { description?: string | null; lead?: string }) {
  const box = useRef<HTMLDivElement>(null)
  const [shown, setShown] = useState('')
  const key = `${lead}\u0000${description ?? ''}`
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const lines = subtitleCandidates(description).map((c) => lead + c)
    const bare = lead.replace(/[\s·]+$/, '')
    if (bare) lines.push(bare)
    const pick = () => {
      const ctx = document.createElement('canvas').getContext('2d')
      const style = getComputedStyle(el.firstElementChild ?? el)
      if (ctx) ctx.font = style.font
      const room = el.clientWidth
      setShown(lines.find((l) => (ctx ? ctx.measureText(l).width : Infinity) <= room) ?? '')
    }
    pick()
    const watch = new ResizeObserver(pick)
    watch.observe(el)
    return () => watch.disconnect()
    // key stands for lead and description.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
  return (
    <div ref={box} className={`market-subtitle${shown ? ' has-text' : ''}`} title={shown ? description ?? undefined : undefined}>
      <Text size="subheadline" tone="secondary">{shown}</Text>
    </div>
  )
}

/** Placeholder rows while a list loads, shaped like the real ones. */
export function SkeletonGrid() {
  return (
    <div className="item-grid skeleton">
      {[0, 1, 2, 3].map((i) => (
        <HStack key={i} gap={14} className="skeleton-row">
          <div className="skeleton-icon" />
          <VStack gap={8}>
            <div className="skeleton-title" />
            <div className="skeleton-subtitle" />
          </VStack>
        </HStack>
      ))}
    </div>
  )
}

/** A loaded image, or nothing until (and unless) it loads. */
function RemoteImage({ src, className, style }: { src: string; className: string; style: CSSProperties }) {
  const [loaded, setLoaded] = useState(false)
  return <img src={src} alt="" draggable={false} onLoad={() => setLoaded(true)} className={`${className}${loaded ? ' loaded' : ''}`} style={style} />
}

function serviceDomain(website: string | null | undefined, name: string, registryName: string | null | undefined) {
  if (website && URL.canParse(website)) {
    const host = new URL(website).hostname
    if (host && host !== 'github.com') return host
  }
  // MCP Registry names are reverse-DNS ("com.notion/mcp"): the owner's domain.
  const owner = registryName?.split('/')[0]
  if (!owner) return null
  const labels = owner.split('.').filter(Boolean)
  // io.github.<user> is a GitHub account, not the service's own site.
  if (labels.length < 2 || (labels[0] === 'io' && labels[1] === 'github')) return name.toLowerCase().includes('github') ? 'github.com' : null
  return `${labels[1]}.${labels[0]}`
}

/** A service's logo from its website favicon, on a white tile; its initial otherwise. `site`: the
 *  service's own domain when it's known (a login's site), even github.com. */
export function ServiceLogo({ website, site, name, registryName, size = 46 }: { website?: string | null; site?: string | null; name: string; registryName?: string | null; size?: number }) {
  const domain = site ?? serviceDomain(website, name, registryName)
  const radius = size * 0.26
  return (
    <div className="market-logo service-logo" style={{ width: size, height: size, borderRadius: radius }}>
      <Text size={size * 0.4} weight="semibold" tone="text" className="service-logo-initial">{name.slice(0, 1).toUpperCase() || '?'}</Text>
      {domain ? (
        <RemoteImage
          src={`https://www.google.com/s2/favicons?domain=${encodeURIComponent(domain)}&sz=128`}
          className="market-logo-image service-logo-image"
          style={{ padding: size * (size <= 26 ? 0.18 : 0.2) }}
        />
      ) : null}
    </div>
  )
}

/** An app's logo from Composio, a letter tile until it loads. */
export function AppLogo({ url, name, size = 46 }: { url?: string | null; name: string; size?: number }) {
  const [loaded, setLoaded] = useState(false)
  return (
    <div aria-hidden className="market-logo" style={{ width: size, height: size, borderRadius: size * 0.28 }}>
      {!loaded ? <Text size={size * 0.4} weight="semibold" tone="secondary">{name.slice(0, 1).toUpperCase()}</Text> : null}
      {url ? (
        <img
          src={url}
          alt=""
          draggable={false}
          onLoad={() => setLoaded(true)}
          className={`market-logo-image${loaded ? ' loaded' : ''}`}
          style={{ padding: size * 0.18 }}
        />
      ) : null}
    </div>
  )
}

export function TileIcon({ name }: { name: string }) {
  return (
    <div className="market-tile">
      <Icon name={name} size={18} weight="medium" />
    </div>
  )
}

export function SkillGlyph() {
  return (
    <div className="market-tile">
      <Icon name="book.pages" size={13} />
    </div>
  )
}

/** Text that opens a web page (replaces the system `Link`). */
export function WebLink({ title, url, className }: { title: string; url: string; className?: string }) {
  return (
    <button className={`plain-link${className ? ` ${className}` : ''}`} title={url} onClick={() => window.kith.app.openExternal(url)}>
      {title}
    </button>
  )
}

/** A full screen's top bar (kit `ScreenHeader`): back on the leading side, centered title, trailing. */
export function ScreenHeader({ title, onBack, trailing }: { title: string; onBack: () => void; trailing?: ReactNode }) {
  return (
    <HStack gap={6} className="market-screen-header">
      <Text as="div" size="compactBody" weight="semibold" tone="text" truncate className="market-screen-title">{title}</Text>
      <IconButton title="Back" icon="chevron.left" onClick={onBack} />
      <Spacer min={8} />
      {trailing}
    </HStack>
  )
}

/**
 * A screen pushed over another inside one modal: the base slides out leading as `top` slides
 * in from the trailing edge (kit's `.move(edge:)` + opacity transitions), and back.
 */
export function SlideStack({ base, top }: { base: ReactNode; top: ReactNode | null }) {
  const { mounted, shown } = usePresence(top !== null)
  const last = useRef(top)
  if (top !== null) last.current = top
  return (
    <div className="market-stack">
      <div className={`market-layer ${shown ? 'off-leading' : ''}`} inert={shown}>{base}</div>
      {mounted ? <div className={`market-layer ${shown ? '' : 'off-trailing'}`}>{top ?? last.current}</div> : null}
    </div>
  )
}

/** Plain text entry for card rows: one line, a secret, or a growing multi-line box. */
export function Field({ value, onChange, placeholder, secret = false, lines, mono = false, label }: {
  value: string
  onChange: (v: string) => void
  placeholder?: string
  secret?: boolean
  /** Multi-line, growing between these line counts (`axis: .vertical` + `.lineLimit`). */
  lines?: [number, number]
  mono?: boolean
  label?: string
}) {
  const className = `market-field${mono ? ' mono' : ''}`
  if (lines) {
    return (
      <textarea
        className={className}
        aria-label={label ?? placeholder}
        value={value}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => onChange(e.target.value)}
        style={{ minHeight: `${lines[0] * 1.3}em`, maxHeight: `${lines[1] * 1.3}em` }}
      />
    )
  }
  return (
    <input
      className={className}
      aria-label={label ?? placeholder}
      type={secret ? 'password' : 'text'}
      value={value}
      placeholder={placeholder}
      spellCheck={false}
      autoComplete="off"
      onChange={(e) => onChange(e.target.value)}
    />
  )
}

/** A danger-colored error line in its own card. */
export function ErrorText({ text }: { text: string }) {
  return <Text tone="danger" className="selectable">{text}</Text>
}

/** Values with something typed in. */
export const filled = (values: Record<string, string>) => Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ''))

/** The window's height, following resizes. */
export function useWindowHeight() {
  const [height, setHeight] = useState(window.innerHeight)
  useEffect(() => {
    const onResize = () => setHeight(window.innerHeight)
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])
  return height
}

/** A Marketplace form in its own modal card (`.kithSheet`). */
export function FormSheet({ open, onClose, width = 520, height = 600, className, children }: { open: boolean; onClose: () => void; width?: number; height?: number; className?: string; children: ReactNode }) {
  const windowHeight = useWindowHeight()
  return (
    <Sheet open={open} onClose={onClose} className={className} width={width} height={Math.min(height, windowHeight - 76)}>
      {children}
    </Sheet>
  )
}
