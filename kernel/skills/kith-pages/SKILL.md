---
name: kith-pages
description: Write an .html or .md page (a design, a report, a diagram) that reads well in the Kith app's page reader on iPhone and Mac.
---
# Pages for the Kith app

The app shows a page like Claude's artifact viewer: it serves the page's folder, so relative files load, draws Mermaid
itself (bundled, offline, themed light and dark), and gives bare HTML and .md its own reading style.

- **Diagrams:** `<pre class="mermaid">…</pre>` in HTML, a ```` ```mermaid ```` fence in .md. Load no script from a CDN,
  mermaid included: the app draws diagrams offline. Leave the Mermaid theme to the app.
- **Viewport:** `<meta name="viewport" content="width=device-width, initial-scale=1">` in the `<head>`.
- **Self-contained:** CSS inline; images in the page's folder, linked by relative path. Web fonts are optional (offline
  they fall back to the system font).
- **Dark mode:** style both schemes with `prefers-color-scheme`, or write bare HTML or .md and let the app colour it.
- A plain .md page is fine: it gets the same look.

Put it on the owner's Feed with the `feed_post` tool (`file` = the page) or `kith feed post --kind page --file PATH`.
In a session kith did not start (a helper inside a plain Claude Code session), name yourself:
`KITH_AGENT=<your agent name> kith feed post --kind page --file PATH`.
