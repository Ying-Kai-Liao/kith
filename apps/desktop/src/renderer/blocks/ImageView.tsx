import { useState } from 'react'
import { BlockIcon, BlockMark } from './BlockIcon'
import { fmtDuration } from './model.ts'
import type { BlockHost, Of } from './types.ts'

/** One picture or a video poster. `file` is a host file id: the page loads only what `resolveFile` hands back, never an address from the block. */
export function ImageView({ block, host }: { block: Of<'image'>; host: BlockHost }) {
  const src = host.resolveFile?.(block.file)
  const [failed, setFailed] = useState(false)
  const ratio = block.ratio ?? 'wide'
  const play = (
    <>
      <span className="blk-play" aria-hidden>
        <BlockMark mark="play" size={16} fill />
      </span>
      {block.seconds ? <span className="blk-duration">{fmtDuration(block.seconds)}</span> : null}
    </>
  )
  return (
    <figure className="blk-image">
      <div className={`blk-image-frame blk-ratio-${ratio}`}>
        {src && !failed ? (
          <img src={src} alt={block.alt} draggable={false} onError={() => setFailed(true)} />
        ) : (
          <div className="blk-image-missing" role="img" aria-label={block.alt}>
            <BlockIcon name="photo" size={22} />
            <span>{block.alt}</span>
          </div>
        )}
        {block.video ? (
          host.onOpen ? (
            <button className="blk-video" aria-label={`Play video, ${block.alt}`} onClick={() => host.onOpen?.({ to: 'file', ref: block.file })}>
              {play}
            </button>
          ) : (
            <span className="blk-video">{play}</span>
          )
        ) : null}
      </div>
      {block.caption ? <figcaption>{block.caption}</figcaption> : null}
    </figure>
  )
}
