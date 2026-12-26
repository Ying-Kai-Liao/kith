// The project page's Files: the newest six under the topics, and "All files" behind the header. Props only, so the
// gallery draws them without a host.
import { useCallback, useRef, useState } from 'react'
import { LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { useLate } from '../work/Row'
import { FileGlyph, FileName, FolderNote, Ring, RING_AFTER_MS, useFitNames, type FilesHost } from './FileBits'
import { ALL_PAGE, filesWord, groupFiles, kindOf, limitFiles, metaWord, PAGE_FILES, type FileItem } from './files'
import { ago, clockWord } from './model'

/** A project's files over every computer, as the page stands. */
export interface PageFiles {
  files: FileItem[]
  total: number
  /** A computer hasn't answered yet. */
  loading: boolean
  /** A computer's latest read didn't come back. */
  failed: boolean
  /** Rows shown from a failed computer's last good read are from then. */
  asOf: number | null
  /** A failed computer has no rows here at all, so the total would be wrong. */
  partial: boolean
}

function FileRow({ project, file, host, now }: { project: string; file: FileItem; host: FilesHost; now: number }) {
  const facts = host.facts(project, file)
  const folder = file.kind === 'folder'
  const getting = useLate(facts.opening?.kind === 'getting' && !facts.opening.here, RING_AFTER_MS)
  const failed = facts.opening?.kind === 'failed' ? facts.opening : null
  // A refusal is only said; anything else offers another try.
  const retry = failed && !failed.refused
  const [note, setNote] = useState(false)
  const closeNote = useCallback(() => setNote(false), [])
  const open = () => (folder && !facts.here ? setNote(true) : host.open(project, file))
  const { who } = facts
  return (
    <div className="pj-file">
      <button className={`wk-row file${getting ? ' getting' : ''}${failed ? (retry ? ' failed' : ' refused') : ''}`} data-nav="row" title={[file.name, who?.name, ago(file.changedAt, now)].filter(Boolean).join(' · ')} onClick={open}>
        <span className="wk-face"><span className="pj-tile"><FileGlyph glyph={kindOf(file).glyph} size={18} /></span></span>
        <span className="wk-text">
          <b data-fit aria-label={file.name}><FileName name={file.name} folder={folder} /></b>
          {getting ? (
            <small role="status"><em>{`Getting it from ${facts.computer}…`}</em></small>
          ) : failed ? (
            <small role="status">
              <FileGlyph glyph="alert" size={13} weight={2} className="fl-alert" />
              <em>{failed.message ?? (failed.here ? "Couldn't open it" : `Couldn't get it from ${facts.computer}`)}</em>
            </small>
          ) : (
            <small>
              <em>{metaWord(file)}</em>
              {who ? (
                <>
                  <i aria-hidden>·</i>
                  <span className="pj-by">
                    <span className="pj-by-face"><LiveBot face={who.face} color={who.color} size={15} id={who.name} animated={false} /></span>
                    <span>{who.name}</span>
                  </span>
                </>
              ) : null}
            </small>
          )}
        </span>
        {retry ? null : getting ? <span className="wk-side"><Ring /></span> : <time className="wk-side">{ago(file.changedAt, now)}</time>}
      </button>
      {retry ? <button className="pj-try press" onClick={() => host.open(project, file)}>Try again</button> : null}
      {note ? <FolderNote name={file.name} computer={facts.computer} onClose={closeNote} /> : null}
    </div>
  )
}

function Rows({ project, files, host, now }: { project: string; files: FileItem[]; host: FilesHost; now: number }) {
  return <div className="wk-rows">{files.map((f) => <FileRow key={`${f.computerId}:${f.id}`} project={project} file={f} host={host} now={now} />)}</div>
}

function FileShapes() {
  const widths = [[34, 22], [46, 30], [28, 26]]
  return widths.map(([title, line]) => (
    <div key={title} className="wk-skel-row pj-file-skel">
      <i className="wk-skel tile" />
      <span>
        <i className="wk-skel" style={{ height: 10, width: `${title}%` }} />
        <i className="wk-skel" style={{ height: 8, width: `${line}%` }} />
      </span>
      <i className="wk-skel time" />
    </div>
  ))
}

/** The page's Files section; nothing for a project without files. */
export function FilesSection({ project, state, host, now, onAll, onRetry }: {
  project: string
  state: PageFiles
  host: FilesHost
  now: number
  onAll: () => void
  onRetry: () => void
}) {
  const root = useRef<HTMLElement>(null)
  useFitNames(root)
  const { files, total, loading, failed, asOf, partial } = state
  const late = useLate(loading && !files.length)
  if (!files.length && !failed && !late) return null
  const more = total > PAGE_FILES
  const count = partial ? '' : asOf ? `as of ${clockWord(asOf, now)}` : filesWord(total)
  return (
    <section ref={root} className="pj-section pj-files" aria-label="Files">
      {files.length && more ? (
        <h2 className="wk-h">
          <button className="wk-head" data-nav="header" aria-label={count ? `All files, ${count}` : 'All files'} onClick={onAll}>
            <span className="wk-title">Files</span>
            <span className="wk-count">
              {count}
              <Icon name="chevron.right" size={10} weight="semibold" />
            </span>
          </button>
        </h2>
      ) : (
        <div className="pj-head-plain">
          <h2 className="wk-title">Files</h2>
          {files.length && count ? <span className="pj-aside">{count}</span> : null}
        </div>
      )}
      {files.length ? (
        <Rows project={project} files={files.slice(0, PAGE_FILES)} host={host} now={now} />
      ) : failed ? (
        <div className="pj-files-fail" role="status">
          <span className="wk-face"><span className="pj-tile"><FileGlyph glyph="stack" size={18} /></span></span>
          <div>
            <b>{"Couldn't read the files"}</b>
            Topics are up to date. The files show here once they can be read.
          </div>
          <button className="pj-try press" onClick={onRetry}>Try again</button>
        </div>
      ) : (
        <div aria-busy aria-label="Loading files"><FileShapes /></div>
      )}
    </section>
  )
}

/** Every file of the project: a search by name, by day, thirty at a time. */
export function AllFiles({ project, files, host, now }: { project: string; files: FileItem[]; host: FilesHost; now: number }) {
  const root = useRef<HTMLDivElement>(null)
  useFitNames(root)
  const [query, setQuery] = useState('')
  const [shown, setShown] = useState(ALL_PAGE)
  const groups = groupFiles(files, now, query)
  const found = groups.reduce((n, g) => n + g.files.length, 0)
  return (
    <div ref={root} className="pj-list">
      <label className="pj-search">
        <Icon name="magnifyingglass" size={14} color="var(--kith-muted)" />
        <input value={query} onChange={(e) => { setQuery(e.target.value); setShown(ALL_PAGE) }} placeholder="Search files" aria-label="Search files" />
      </label>
      {limitFiles(groups, shown).map((g) => (
        <section key={g.title} className="pj-group">
          <h3 className="pj-group-title">{g.title}</h3>
          <Rows project={project} files={g.files} host={host} now={now} />
        </section>
      ))}
      {found > shown ? <button className="pj-more press" onClick={() => setShown(shown + ALL_PAGE)}>Load more files</button> : null}
      {!found ? <p className="pj-empty">{query.trim() ? 'No files match.' : 'No files yet.'}</p> : null}
    </div>
  )
}
