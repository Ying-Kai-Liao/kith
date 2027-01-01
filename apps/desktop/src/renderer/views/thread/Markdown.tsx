import { memo, useEffect, useState, type ReactNode } from 'react'
import { parseMarkdown, type Block } from './markdown-blocks.ts'
import { cachedDiagram, drawDiagram, type Diagram } from './mermaid.ts'
import { useDark } from '../../lib/theme'
import { Hairline } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { findLinks } from '../../../shared/links.ts'
import { WebLink } from './Links'
import './markdown.css'

// The Mac's Markdown for messages: the blocks from `markdown-blocks.ts`, with inline styling like
// `AttributedString(markdown:)`.

/** Inline Markdown: `code` (tinted), **bold**, *italic*, ~~strike~~, [links](url). */
export function inline(text: string, key = 'i'): ReactNode[] {
  const out: ReactNode[] = []
  // Code spans first: nothing inside them is styled.
  text.split(/(`[^`\n]+`)/).forEach((part, i) => {
    if (part.length > 2 && part.startsWith('`') && part.endsWith('`')) {
      out.push(
        <code key={`${key}${i}`} className="md-code-span">
          {part.slice(1, -1)}
        </code>,
      )
    } else if (part) out.push(...emphasis(part, `${key}${i}-`))
  })
  return out
}

const pattern = /\[([^\]]+)\]\(([^)\s]+)\)|\*\*([^*]+)\*\*|__([^_]+)__|~~([^~]+)~~|\*([^*\n]+)\*|(?<![\w])_([^_\n]+)_(?![\w])/
// `bare` is off inside a link's own words: an address there must not become a link within a link.
function emphasis(text: string, key: string, bare = true): ReactNode[] {
  const out: ReactNode[] = []
  let rest = text
  let n = 0
  while (rest) {
    const m = pattern.exec(rest)
    const link = bare ? findLinks(rest)[0] : undefined
    const k = `${key}${n++}`
    // An address that starts before any mark is taken whole, so an underscore in it stays part of it.
    if (link && (!m || link.start < m.index)) {
      if (link.start > 0) out.push(rest.slice(0, link.start))
      out.push(<WebLink key={k} href={link.href}>{link.text}</WebLink>)
      rest = rest.slice(link.start + link.text.length)
      continue
    }
    if (!m) {
      out.push(rest)
      break
    }
    if (m.index > 0) out.push(rest.slice(0, m.index))
    if (m[1] !== undefined) {
      const url = m[2]!
      // Only web and mail links are links; anything else (javascript:, file:, ...) stays plain text.
      if (!/^(https?|mailto):/i.test(url)) out.push(<span key={k}>{emphasis(m[1], `${k}-`, bare)}</span>)
      else out.push(
        <WebLink key={k} href={url.replace(/^[a-z]+:/i, (s) => s.toLowerCase())} title={url}>
          {emphasis(m[1], `${k}-`, false)}
        </WebLink>,
      )
    } else if (m[3] !== undefined || m[4] !== undefined) out.push(<strong key={k} className="md-strong">{emphasis(m[3] ?? m[4]!, `${k}-`, bare)}</strong>)
    else if (m[5] !== undefined) out.push(<s key={k}>{emphasis(m[5], `${k}-`, bare)}</s>)
    else out.push(<em key={k}>{emphasis(m[6] ?? m[7]!, `${k}-`, bare)}</em>)
    rest = rest.slice(m.index + m[0].length)
  }
  return out
}

const MarkdownBlock = memo(function MarkdownBlock({ block }: { block: Block }) {
  switch (block.kind) {
    case 'paragraph':
      return <div className="md-text md-spaced md-body">{inline(block.text)}</div>
    case 'heading':
      return (
        <div className={`md-text md-spaced md-heading-${Math.min(block.level, 3)}`}>
          {inline(block.text)}
        </div>
      )
    case 'bullet':
      return (
        <HStack align="baseline" gap={6} className="md-spaced md-body" style={{ paddingLeft: block.depth * 16 }}>
          <Text tone="secondary" className="md-marker">{block.marker}</Text>
          <span className="md-text md-bullet-text">{inline(block.text)}</span>
        </HStack>
      )
    case 'rule':
      return <Hairline className="md-rule" />
    case 'table': {
      const columns = Math.max(block.header.length, ...block.rows.map((r) => r.length))
      const cols = Array.from({ length: columns }, (_, i) => i)
      return (
        <div className="md-table-scroll">
          <div className="md-table md-body" style={{ gridTemplateColumns: `repeat(${columns}, max-content)` }}>
            {cols.map((i) => (
              <Text key={`h${i}`} weight="semibold">{inline(block.header[i] ?? '', `h${i}`)}</Text>
            ))}
            {block.rows.map((row, r) => [
              <Hairline key={`l${r}`} style={{ gridColumn: `1 / span ${columns}` }} />,
              ...cols.map((i) => <span key={`${r}-${i}`}>{inline(row[i] ?? '', `${r}-${i}`)}</span>),
            ])}
          </div>
        </div>
      )
    }
    case 'quote':
      return <div className="md-text md-spaced md-body md-quote">{inline(block.text)}</div>
    case 'code':
      if (!block.open && block.language.trim().toLowerCase() === 'mermaid') return <MermaidBlock source={block.text} />
      return <CodeBlock text={block.text} />
  }
}, (a, b) => JSON.stringify(a.block) === JSON.stringify(b.block))

function CodeBlock({ text }: { text: string }) {
  return (
    <div className="md-code">
      <pre className="md-code-text">{text}</pre>
    </div>
  )
}

/** A ```mermaid fence drawn as its diagram, or its code block until it's drawn and whenever it can't be. Wide
 *  diagrams scroll inside the block. */
function MermaidBlock({ source }: { source: string }) {
  const dark = useDark()
  const [drawn, setDrawn] = useState<{ source: string; dark: boolean; diagram: Diagram | null }>()
  const diagram = drawn && drawn.source === source && drawn.dark === dark ? drawn.diagram : cachedDiagram(source, dark)
  useEffect(() => {
    if (diagram !== undefined) return
    let live = true
    void drawDiagram(source, dark).then((d) => live && setDrawn({ source, dark, diagram: d }))
    return () => {
      live = false
    }
  }, [source, dark, diagram])
  if (!diagram) return <CodeBlock text={source} />
  return (
    <div className="md-code md-diagram">
      <img src={diagram.url} width={diagram.width} height={diagram.height} alt="Diagram" draggable={false} />
    </div>
  )
}

/** The desktop's Markdown for messages; a block that didn't change keeps its rendering. */
export const MarkdownText = memo(function MarkdownText({ text }: { text: string }) {
  const blocks = parseMarkdown(text)
  return (
    <VStack gap={10} shrink className="markdown selectable">
      {blocks.map((b, i) => (
        <MarkdownBlock key={i} block={b} />
      ))}
    </VStack>
  )
})
