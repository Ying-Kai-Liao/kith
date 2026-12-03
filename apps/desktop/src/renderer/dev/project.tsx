// Dev-only project page (`npm run blocks`, /project.html): the Release kind's sample (kernel/kinds/release/sample.json)
// drawn as the owner's page, and the unbound topic list, beside each other. `?states` stales one section and fails
// another; The fixtures load only through this dynamic import, behind
// import.meta.env.DEV, so neither can reach a production bundle. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'

if (import.meta.env.DEV) {
  void Promise.all([
    import('./DevProject'),
    import('../../../../../kernel/kinds/release/sample.json'),
    import('../../../../../kernel/kinds/release/kind.json'),
  ]).then(([{ DevProject }, sample, kind]) => {
    createRoot(document.getElementById('root')!).render(<DevProject sample={sample.default} kind={kind.default} />)
  })
}
