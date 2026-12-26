// The files line under a project's rows on Work: the names that changed last, and the count. A name opens that file; the
// rest of the line opens the project page at Files.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Icon } from '../../components/Icon'
import { FileGlyph, FileName, FolderNote, Ring, RING_AFTER_MS, useFitNames, type FilesHost } from '../project/FileBits'
import { filesWord, type FileItem } from '../project/files'
import { ago, clockWord } from '../project/model'
import { useLate } from './Row'

/** A project's line. */
export interface WorkFiles {
  /** The newest three at most. */
  files: FileItem[]
  total: number
  /** Set when a computer's read failed: the names are from then. */
  asOf: number | null
  /** The line came after the topics, so it fades in. */
  late?: boolean
}

/** How long "Couldn't get it" stays, unless a click comes first. */
const FAILED_MS = 10_000

function Name({ project, file, host, now, className, said, onFolder, refit }: {
  project: string
  file: FileItem
  host: FilesHost
  now: number
  className: string
  /** This is the failed open the line is reporting. */
  said: boolean
  onFolder: (file: FileItem, left: number) => void
  /** Fits the line's names again: the ring takes room from this one. */
  refit: () => void
}) {
  const facts = host.facts(project, file)
  const folder = file.kind === 'folder'
  const getting = useLate(facts.opening?.kind === 'getting' && !facts.opening.here, RING_AFTER_MS)
  // A refusal's mark goes with its words; a fetch that can be tried again stays marked.
  const failed = facts.opening?.kind === 'failed' && (!facts.opening.refused || said)
  useLayoutEffect(refit, [getting, refit])
  return (
    <button
      className={`wk-fname${getting ? ' getting' : ''}${said ? ' said' : ''}${className}`}
      data-fit="held"
      data-name
      title={[file.name, facts.who?.name, ago(file.changedAt, now)].filter(Boolean).join(' · ')}
      aria-label={file.name}
      aria-busy={getting || undefined}
      onClick={(e) => (folder && !facts.here ? onFolder(file, e.currentTarget.offsetLeft) : host.open(project, file))}
    >
      {getting ? <Ring /> : failed ? <FileGlyph glyph="alert" size={13} weight={2} /> : null}
      <FileName name={file.name} folder={folder} />
    </button>
  )
}

/** The failed open to report: the latest of the shown names, until a click or ten seconds. */
function useFailure(project: string, files: FileItem[], host: FilesHost) {
  const latest = files
    .flatMap((file) => {
      const opening = host.facts(project, file).opening
      return opening?.kind === 'failed' ? [{ file, opening }] : []
    })
    .sort((a, b) => b.opening.at - a.opening.at)[0]
  const at = latest?.opening.at
  const [dismissed, setDismissed] = useState<number>()
  useEffect(() => {
    if (at === undefined) return
    const dismiss = () => setDismissed(at)
    const timer = setTimeout(dismiss, Math.max(0, at + FAILED_MS - Date.now()))
    // After the click has done its own work, so a click on "Try again" still finds it.
    const click = () => setTimeout(dismiss)
    window.addEventListener('click', click)
    return () => {
      clearTimeout(timer)
      window.removeEventListener('click', click)
    }
  }, [at])
  return latest && at !== dismissed && Date.now() - latest.opening.at < FAILED_MS ? latest : undefined
}

/** ← and → move across the names, Esc goes back to the line, ↑ and ↓ leave it as they leave the line. */
function lineKeys(e: KeyboardEvent<HTMLDivElement>) {
  if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return
  const hit = e.currentTarget.querySelector<HTMLElement>('.wk-files-hit')!
  const names = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-name]')].filter((n) => n.offsetParent)
  const i = names.indexOf(document.activeElement as HTMLElement)
  const move = (to?: HTMLElement) => {
    e.preventDefault()
    e.stopPropagation()
    to?.focus()
  }
  if (e.key === 'ArrowRight') move(names[Math.min(names.length - 1, i + 1)])
  else if (e.key === 'ArrowLeft') move(i > 0 ? names[i - 1] : hit)
  else if (i >= 0 && e.key === 'Escape') move(hit)
  // The page's arrowNav goes on from the line.
  else if (i >= 0 && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) hit.focus()
}

export function FilesLine({ project, work, host, now, onOpenProject }: {
  project: { id: string; name: string }
  work: WorkFiles
  host: FilesHost
  now: number
  onOpenProject: () => void
}) {
  const root = useRef<HTMLDivElement>(null)
  const refit = useFitNames(root)
  const [folder, setFolder] = useState<{ file: FileItem; left: number } | null>(null)
  const failure = useFailure(project.id, work.files, host)
  const words = filesWord(work.total)
  const refused = failure?.opening.refused
  return (
    <div ref={root} className={`wk-files${work.late ? ' late' : ''}${refused ? ' refused' : ''}`} onKeyDown={lineKeys}>
      <button className="wk-files-hit" data-nav="files" aria-label={`${project.name}: ${words}`} onClick={onOpenProject} />
      <span className="wk-files-icon"><FileGlyph glyph="stack" size={16} /></span>
      <span className="wk-files-names">
        {work.files.map((file, i) => (
          <span key={`${file.computerId}:${file.id}`} style={{ display: 'contents' }}>
            {i ? <i className={i === 2 ? 'third' : undefined} aria-hidden>·</i> : null}
            <Name project={project.id} file={file} host={host} now={now} className={i === 2 ? ' third' : ''} said={file === failure?.file} onFolder={(f, left) => setFolder({ file: f, left })} refit={refit} />
          </span>
        ))}
      </span>
      {failure ? (
        <span className="wk-files-failed" role="status">
          <span>{failure.opening.message ?? "Couldn't get it"}</span>
          {refused ? null : (
            <>
              {'·'}
              <button onClick={() => host.open(project.id, failure.file)}>Try again</button>
            </>
          )}
        </span>
      ) : (
        <span className="wk-files-count">
          {work.asOf ? `as of ${clockWord(work.asOf, now)}` : words}
          <Icon name="chevron.right" size={10} weight="semibold" />
        </span>
      )}
      {folder ? <FolderNote name={folder.file.name} computer={host.facts(project.id, folder.file).computer} left={folder.left} onClose={() => setFolder(null)} /> : null}
    </div>
  )
}
