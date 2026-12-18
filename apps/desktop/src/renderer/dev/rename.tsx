// Dev-only gallery of Settings › Account › Your devices' "Rename…" dialog (`/rename.html?s=<scene>`): the name filled in, and
// a refused save keeping the dialog open with the reason. Static data, no main process. Taken by tools/screens.mjs for the
// Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import '../components/overlay.css'
import { RenameComputerDialog } from '../views/settings/RenameComputerDialog'

const scene = new URLSearchParams(location.search).get('s') ?? 'rename'

createRoot(document.getElementById('root')!).render(
  <div style={{ background: 'var(--background)', minHeight: '100vh' }} data-shot={scene}>
    <RenameComputerDialog open name="Studio Mac" onClose={() => {}} onSave={() => Promise.reject(new Error('Kith cloud is busy. Try again in a moment.'))} />
  </div>,
)
