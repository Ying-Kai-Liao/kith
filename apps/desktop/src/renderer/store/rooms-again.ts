// Reading `myRooms` again for an invited person. The host sends them a room's entries but never its row, so the count,
// the preview's order and the mute are only as fresh as the last read.

/** A burst of entries (an agent streaming) is one read. */
export const ROOMS_AGAIN_MS = 500

/** Runs `read` once, `ms` after the first call since it last ran. Not reset by later calls, so a stream can't starve it. */
export function coalesced(read: () => void, ms = ROOMS_AGAIN_MS) {
  let timer: ReturnType<typeof setTimeout> | null = null
  return {
    soon() {
      timer ??= setTimeout(() => {
        timer = null
        read()
      }, ms)
    },
    cancel() {
      if (timer) clearTimeout(timer)
      timer = null
    },
  }
}

/** A read or a mute on another device sends an invited person nothing: coming back to the window reads them. */
export function onWindowFocus(run: () => void): () => void {
  if (typeof window === 'undefined') return () => {}
  window.addEventListener('focus', run)
  return () => window.removeEventListener('focus', run)
}
