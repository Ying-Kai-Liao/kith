// Dev-only block gallery (`npm run blocks`): every shared fixture in its place, light and dark, normal and large
// text. The gallery and its generated fixtures load only through this dynamic import, behind import.meta.env.DEV,
// so neither can reach a production bundle. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'

if (import.meta.env.DEV) {
  void import('../blocks/gallery/BlocksGallery').then(({ BlocksGallery }) => {
    createRoot(document.getElementById('root')!).render(<BlocksGallery />)
  })
}
