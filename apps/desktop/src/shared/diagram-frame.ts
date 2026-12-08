type Frame = { url: string; osProcessId: number; frames: Frame[] }

/** Ends the process of a window's diagram frame (renderer views/thread/mermaid-frame.html), for the main process: a
 *  long layout can't be stopped from the page. Never the window's own process. */
export function stopDiagramFrame(main: Frame, kill: (pid: number, signal: 'SIGKILL') => void = process.kill) {
  for (const frame of main.frames) {
    if (!/\/mermaid-frame[^/?]*\.html($|\?)/.test(frame.url) || frame.osProcessId === main.osProcessId) continue
    try {
      kill(frame.osProcessId, 'SIGKILL')
    } catch {
      // Gone already.
    }
  }
}
