# page-host

The page host's shared files. Both apps load them: the iOS reader and the Mac (Electron) page viewer serve agent pages (HTML fragments, full pages and markdown) from a `kith-page://` scheme and inject these libraries, so diagrams and code render offline and the same way everywhere. SwiftPM cannot reach outside its package, so iOS keeps checked copies under `apps/ios/Kit/Sources/KithUI/Resources/`: `Mermaid/mermaid.min.js` (the chat renderer uses it too) and `PageHost/` (`page-host.css`, `page-host.js`, `marked.min.js`, `highlight.min.js`, and `Fixtures/` for the Screens demo). The desktop chat also draws ```` ```mermaid ```` fences with `vendor/mermaid.min.js` (`apps/desktop/src/renderer/views/thread/mermaid.ts`).

## page-host.css and page-host.js

The host's own styling and glue, loaded by both apps (designer's spec, 2026-12-08). Edit them here and copy the files to `apps/ios/Kit/Sources/KithUI/Resources/PageHost/`; CI compares the copies.

- `page-host.css`: everything sits in `@layer kith`, so a page's own rules always win. Base part for every page, reader part for `.md` and unstyled `.html`.
- `page-host.js`: reader mode, markdown, mermaid with Kith's theme, the diagram frame. Needs `mermaid` loaded first (and `marked` + `hljs` for `.md`).
- The `.md` text sits in `<script type="text/markdown" id="kith-md">`: the host escapes `</script` as `<\/script` and `<!--` as `<\!--`, and the script undoes it.

Messages to the native host (iOS `window.webkit.messageHandlers.kithPage.postMessage`, Mac `window.kithPage.<type>`):

- `{type: 'ready', ground, dark}`: the page's background as a CSS `rgb()` string (white for a styled page with none) and whether it is dark. Sent after the page is laid out, again on `load` and when the app's light/dark changes. The host paints its web view with it.
- `{type: 'openDiagram', title, svg, dark}`: the full-screen diagram viewer.

`window.kithPageHost.config(dark)` is the mermaid config with Kith's theme; the iOS chat's diagram renderer uses it so chat and pages look the same.

## vendor/

Committed browser builds, byte-identical copies of the pinned packages' files (`package.json` pins them, `package-lock.json` locks them):

| file | from | global |
| --- | --- | --- |
| `mermaid.min.js` | `mermaid/dist/mermaid.min.js` (11.17.2, the same version iOS bundles) | `mermaid` |
| `marked.min.js` | `marked/lib/marked.umd.js` (the package ships no separate .min file) | `marked` |
| `highlight.min.js` | `@highlightjs/cdn-assets/highlight.min.js` (common languages, no theme css; our CSS styles the tokens) | `hljs` |

CI (`licenses` job) runs `npm ci` here and `cmp`s each file, and `vendor/mermaid.min.js` against the iOS copy.

### Update a pin

1. Change the version in `package.json`, then `npm install --ignore-scripts`.
2. Copy the files from the table above over `vendor/`.
3. If mermaid changed, also update `apps/ios/Kit/Mermaid` and its Resources copy so one mermaid stays everywhere.
4. `node scripts/notices/generate.mjs` to refresh `THIRD_PARTY_NOTICES.md`.

## fixtures/

Made-up pages for trying the host; no private content.

- `a-plan-review.html`: a fragment (no doctype, head or viewport) with `<pre class="mermaid">` the host must render.
- `b-full-page-cdn.html`: a full page that loads mermaid from a CDN script itself.
- `c-notes.md`: markdown with a ```` ```mermaid ```` block, a table and code.
