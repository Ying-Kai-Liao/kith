// Dev-only gallery of the roster's low-space card with its dismiss x (`/machine-notice.html`): two computers, "MacBookPro"
// and a short "Mini", each with about 11 GB and 9 GB free where agents work, at the sidebar's narrowest width (260 px).
// Static health answers, no main process. Screens are taken by hand for the dismiss PR. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../demo/bridge'
import '../styles/theme.css'
import type { HostDisk, HostHealth } from '@shared/host-contract.gen'
import type { BotStore } from '../store/bot-store'
import { MachineNotice } from '../views/settings/MachineNow'
import '../views/settings/settings-window.css'

const GB = 1e9

const disk = (freeGB: number): HostDisk => ({
  mount: '/System/Volumes/Data', name: 'Data', totalBytes: 500 * GB, freeBytes: freeGB * GB, kith: ['machine', 'agents'],
})

const lowSpace = (freeGB: number): HostHealth => ({
  at: Date.now(),
  cpu: { percent: 22, cores: 10, load1: 2 },
  memory: { pressure: 'normal', usedBytes: 9 * GB, totalBytes: 16 * GB, swapUsedBytes: 0, swapTotalBytes: 0 },
  disks: [disk(freeGB)],
  gate: { running: 1, waiting: 0, blocked: null, maxRunning: 4 },
  claudeProcesses: 3,
  state: 'lowDisk',
  holding: false,
} as unknown as HostHealth)

/** Just enough of a BotStore for MachineNotice: an owned, online Mac that answers hostHealth with fixed numbers. */
function fakeStore(id: string, hostName: string, health: HostHealth): BotStore {
  const model = { subscribe: () => () => {}, getVersion: () => 0 }
  return {
    ...model,
    hostName,
    computer: { id },
    isOwner: true,
    connection: { kind: 'online' },
    client: { call: async () => health },
  } as unknown as BotStore
}

const stores = [
  fakeStore('dev-computer-macbookpro', 'MacBookPro', lowSpace(11)),
  fakeStore('dev-computer-mini', 'Mini', lowSpace(9)),
]

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)', padding: 16 }}>
    <div style={{ width: 260, display: 'flex', flexDirection: 'column', gap: 12 }}>
      {stores.map((store) => <MachineNotice key={store.computer.id} store={store} />)}
    </div>
  </div>,
)
