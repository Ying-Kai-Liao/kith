import assert from 'node:assert/strict'
import { test } from 'node:test'
import { stopDiagramFrame } from './diagram-frame.ts'

const frame = (url: string, osProcessId: number) => ({ url, osProcessId, frames: [] })

test('only the diagram frame is ended, and never the window itself', () => {
  const killed: number[] = []
  const main = {
    url: 'file:///app/renderer/index.html?window=chat',
    osProcessId: 1,
    frames: [
      frame('file:///app/renderer/assets/mermaid-frame-Ab12.html', 2),
      // As the dev server serves it.
      frame('http://localhost:5173/views/thread/mermaid-frame.html?no-inline', 3),
      frame('file:///app/renderer/assets/mermaid-frame-Ab12.html', 1),
      frame('https://example.com/other.html', 4),
      frame('about:blank', 5),
    ],
  }
  stopDiagramFrame(main, (pid) => killed.push(pid))
  assert.deepEqual(killed, [2, 3])
})

test('a process that is gone already is no error', () => {
  const main = { url: '', osProcessId: 1, frames: [frame('file:///a/mermaid-frame.html', 2)] }
  stopDiagramFrame(main, () => {
    throw new Error('ESRCH')
  })
})
