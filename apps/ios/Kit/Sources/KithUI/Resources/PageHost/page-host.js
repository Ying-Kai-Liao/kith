/* Kith page host script (reference implementation, designer 2026-12-08).
   Loaded after the bundled mermaid.min.js, before the page's own scripts (see SPEC.md, "Prelude").
   Does: reader mode for md + unstyled html, markdown -> html, mermaid with Kith's theme, the diagram frame
   (fit or scroll sideways, fade edges, open button), wide tables. Never restyles a styled page. */
(() => {
  const doc = document.documentElement

  // ---- mermaid theme: Kith palette, 'base' theme ----
  const FONT = '-apple-system, "SF Pro Text", system-ui, "Helvetica Neue", sans-serif'
  const LIGHT = {
    darkMode: false, background: '#FFFFFF', fontFamily: FONT, fontSize: '16px',
    primaryColor: '#F6F6FA', primaryBorderColor: '#D9DBE3', primaryTextColor: '#14161B',
    secondaryColor: '#FFFFFF', secondaryBorderColor: '#D9DBE3', secondaryTextColor: '#14161B',
    tertiaryColor: '#FFFFFF', tertiaryBorderColor: '#ECEDF2', tertiaryTextColor: '#14161B',
    lineColor: '#8A8F9C', textColor: '#14161B', titleColor: '#6B7280',
    clusterBkg: '#FBFBFD', clusterBorder: '#E2E4EA', edgeLabelBackground: '#FFFFFF',
    nodeTextColor: '#14161B', mainBkg: '#F6F6FA', nodeBorder: '#D9DBE3',
    noteBkgColor: '#ECEDF2', noteBorderColor: '#D9DBE3', noteTextColor: '#3A3D45',
    actorBkg: '#F6F6FA', actorBorder: '#D9DBE3', actorTextColor: '#14161B', actorLineColor: '#C4C7D0',
    signalColor: '#3A3D45', signalTextColor: '#14161B', labelBoxBkgColor: '#F6F6FA', labelBoxBorderColor: '#D9DBE3',
    labelTextColor: '#14161B', loopTextColor: '#6B7280', activationBkgColor: '#ECEDF2', activationBorderColor: '#C4C7D0',
    sequenceNumberColor: '#FFFFFF', stateBkg: '#F6F6FA', stateLabelColor: '#14161B', compositeBackground: '#FBFBFD',
    altBackground: '#FBFBFD', transitionColor: '#8A8F9C', specialStateColor: '#14161B',
  }
  const DARK = {
    ...LIGHT, darkMode: true, background: '#14161B',
    primaryColor: '#1E2129', primaryBorderColor: '#3A3F4B', primaryTextColor: '#FFFFFF',
    secondaryColor: '#14161B', secondaryBorderColor: '#3A3F4B', secondaryTextColor: '#FFFFFF',
    tertiaryColor: '#14161B', tertiaryBorderColor: '#2C303A', tertiaryTextColor: '#FFFFFF',
    lineColor: '#7C8290', textColor: '#FFFFFF', titleColor: '#B4BAC4',
    clusterBkg: '#181B22', clusterBorder: '#2C303A', edgeLabelBackground: '#14161B',
    nodeTextColor: '#FFFFFF', mainBkg: '#1E2129', nodeBorder: '#3A3F4B',
    noteBkgColor: '#2C303A', noteBorderColor: '#3A3F4B', noteTextColor: '#D5D9E0',
    actorBkg: '#1E2129', actorBorder: '#3A3F4B', actorTextColor: '#FFFFFF', actorLineColor: '#4A505D',
    signalColor: '#D5D9E0', signalTextColor: '#FFFFFF', labelBoxBkgColor: '#1E2129', labelBoxBorderColor: '#3A3F4B',
    labelTextColor: '#FFFFFF', loopTextColor: '#B4BAC4', activationBkgColor: '#2C303A', activationBorderColor: '#4A505D',
    sequenceNumberColor: '#14161B', stateBkg: '#1E2129', stateLabelColor: '#FFFFFF', compositeBackground: '#181B22',
    altBackground: '#181B22', transitionColor: '#7C8290', specialStateColor: '#FFFFFF',
  }
  const THEME_CSS = `
    .node rect, .node polygon, .cluster rect, .actor, .note { stroke-width: 1px; }
    .cluster-label, .cluster-label span, .cluster text { font-weight: 600; }
    .edgeLabel, .edgeLabel p, .edgeLabel span { font-size: 13px; }
    .flowchart-link, .transition { stroke-width: 1.25px; }`

  // dark = the page's own ground is dark (a light-only page in a dark app keeps light diagrams)
  function groundIsDark() {
    const pick = (el) => el && getComputedStyle(el).backgroundColor
    let c = pick(document.body)
    if (!c || c === 'rgba(0, 0, 0, 0)' || c === 'transparent') c = pick(doc)
    const m = c && c.match(/\d+(\.\d+)?/g)
    if (!m || (m.length > 3 && +m[3] === 0)) return doc.classList.contains('kith-reader') && matchMedia('(prefers-color-scheme: dark)').matches
    const [r, g, b] = m.map(Number)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b < 110
  }

  function hostConfig(dark) {
    return {
      startOnLoad: false, securityLevel: 'strict', suppressErrorRendering: true, theme: 'base', themeVariables: dark ? DARK : LIGHT,
      themeCSS: THEME_CSS, fontFamily: FONT, htmlLabels: false,
      flowchart: { htmlLabels: false, useMaxWidth: false, padding: 12, nodeSpacing: 36, rankSpacing: 44, curve: 'basis' },
      sequence: { useMaxWidth: false, mirrorActors: false, actorMargin: 48 },
      state: { useMaxWidth: false }, er: { useMaxWidth: false }, class: { useMaxWidth: false },
    }
  }

  // A page that calls mermaid itself keeps working, but drawing goes through the host (one theme, one frame).
  // A page's theme 'base' + themeVariables is a real choice and is kept; 'default'/'dark'/'neutral' are not.
  let pageConfig = {}
  const M = window.mermaid
  // The host's own initialize: render() must not go through the wrapper below, or it would record the host's
  // config as the page's and treat every later draw as a page theme.
  let rawInit = () => {}
  if (M && !M.__kith) {
    const init = rawInit = M.initialize.bind(M)
    M.initialize = (cfg = {}) => { pageConfig = cfg; init({ ...cfg, startOnLoad: false }) }
    M.run = () => render()
    M.init = () => render()
    M.contentLoaded = () => {}
    M.__kith = true
    init({ startOnLoad: false })
  }

  // ---- reader mode ----
  function decideMode() {
    const md = document.getElementById('kith-md')
    const styled = document.querySelector('style:not(#kith-base), link[rel~="stylesheet"]')
    if (md || !styled) doc.classList.add('kith-reader')
  }

  // ---- markdown (window.marked + window.hljs bundled with the host) ----
  function renderMarkdown() {
    const src = document.getElementById('kith-md')
    if (!src || !window.marked) return
    // The host escapes `</script` and `<!--` as `<\/script` and `<\!--` so the md can sit in a script element.
    const text = src.textContent.replace(/<\\\/script/gi, '</script').replace(/<\\!--/g, '<!--')
      .replace(/^---\r?\n[\s\S]*?\r?\n---\r?\n/, '')   // front matter is not shown
    const html = window.marked.parse(text, { gfm: true, breaks: false })
    const main = document.createElement('article')
    main.className = 'kith-md'
    main.innerHTML = html
    for (const code of main.querySelectorAll('pre > code.language-mermaid')) {
      const pre = document.createElement('pre'); pre.className = 'mermaid'; pre.textContent = code.textContent
      code.parentElement.replaceWith(pre)
    }
    if (window.hljs) for (const code of main.querySelectorAll('pre > code')) window.hljs.highlightElement(code)
    // the md sits in a script in <head>; the article goes into <body>
    const body = document.body || doc.appendChild(document.createElement('body'))
    body.prepend(main); src.remove()
    const h1 = main.querySelector('h1')
    if (h1) document.title = h1.textContent
  }

  // ---- tables in reader mode: their own sideways scroller ----
  function wrapTables() {
    if (!doc.classList.contains('kith-reader')) return
    for (const t of document.querySelectorAll('table')) {
      if (t.parentElement.classList.contains('kith-table')) continue
      const w = document.createElement('div'); w.className = 'kith-table'
      t.replaceWith(w); w.appendChild(t)
      if (t.scrollWidth > w.clientWidth + 1) w.classList.add('kd-wide')
    }
  }

  // ---- diagrams ----
  const OPEN_ICON = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 2.5h4v4M13.5 2.5 9 7M6.5 13.5h-4v-4M2.5 13.5 7 9"/></svg>'
  // Three ways a diagram sits in the page, by fit = available width / natural width:
  //   fit >= 0.7          FIT       drawn whole (never above 100%)
  //   0.35 <= fit < 0.7   SCROLL    drawn at 70% (16 px labels -> 11.2 px, Apple's 11 pt floor), scrolls sideways
  //   fit < 0.35          OVERVIEW  drawn whole as a thumbnail (more than ~3 screens of scrolling is worse than
  //                                 opening it); tap opens it full screen
  const READABLE = 0.7, OVERVIEW = 0.35
  let n = 0, running = null

  function place(frame) {
    const scroll = frame.querySelector('.kd-scroll'), svg = scroll.querySelector('svg')
    const w = +svg.dataset.w, h = +svg.dataset.h
    const avail = scroll.clientWidth
    const fit = avail / w
    const scale = fit >= READABLE ? Math.min(1, fit) : fit >= OVERVIEW ? READABLE : fit
    svg.setAttribute('width', Math.round(w * scale)); svg.setAttribute('height', Math.round(h * scale))
    const wide = w * scale > avail + 1
    frame.classList.toggle('kd-wide', wide)
    frame.classList.toggle('kd-overview', fit < OVERVIEW)
    // a top-down diagram keeps its spine in view: start centred; a left-right one starts at its start
    if (wide && !frame.dataset.kithPlaced) scroll.scrollLeft = h > w * 0.8 ? (scroll.scrollWidth - avail) / 2 : 0
    frame.dataset.kithPlaced = '1'
    edges(frame)
  }
  function edges(frame) {
    const s = frame.querySelector('.kd-scroll')
    frame.classList.toggle('kd-more-l', s.scrollLeft > 2)
    frame.classList.toggle('kd-more-r', s.scrollLeft + s.clientWidth < s.scrollWidth - 2)
  }

  async function drawOne(el, dark) {
    const source = el.dataset.kithSource || el.textContent
    el.dataset.kithSource = source
    try {
      const { svg } = await window.mermaid.render('kith-d' + ++n, source.trim())
      el.innerHTML = `<div class="kd-scroll">${svg}</div><button class="kd-open" type="button" aria-label="Open diagram">${OPEN_ICON}</button><div class="kd-hint" aria-hidden="true"></div>`
      const s = el.querySelector('svg'), vb = s.viewBox.baseVal
      s.dataset.w = Math.ceil(vb && vb.width ? vb.width : s.getBBox().width)
      s.dataset.h = Math.ceil(vb && vb.height ? vb.height : s.getBBox().height)
      s.removeAttribute('style')
      el.classList.add('kith-diagram'); el.dataset.kith = 'drawn'
      place(el)
      el.querySelector('.kd-scroll').addEventListener('scroll', () => edges(el), { passive: true })
      const open = () => openDiagram(el)
      el.querySelector('.kd-open').addEventListener('click', (e) => { e.stopPropagation(); open() })
      el.querySelector('.kd-scroll').addEventListener('click', open)
    } catch (e) {
      // mermaid leaves its scratch element in the body when it fails
      document.getElementById('dkith-d' + n)?.remove()
      el.textContent = source
      el.dataset.kith = 'failed'
      const note = document.createElement('p'); note.className = 'kd-fail'; note.textContent = 'This diagram didn’t draw.'
      el.after(note)
    }
  }

  async function render() {
    if (running) return running
    running = (async () => {
      const dark = groundIsDark()
      const keepPage = pageConfig.theme === 'base' && pageConfig.themeVariables
      rawInit(keepPage ? { ...hostConfig(dark), ...pageConfig, startOnLoad: false } : hostConfig(dark))
      for (const el of document.querySelectorAll('pre.mermaid:not([data-kith]), div.mermaid:not([data-kith])')) await drawOne(el, dark)
    })()
    try { await running } finally { running = null }
  }

  // redraw on light/dark change (only matters when the ground follows the app)
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
    for (const el of document.querySelectorAll('.kith-diagram')) { el.removeAttribute('data-kith'); el.classList.remove('kith-diagram') }
    render()
  })
  let rt; addEventListener('resize', () => { clearTimeout(rt); rt = setTimeout(() => document.querySelectorAll('.kith-diagram').forEach(place), 80) })

  // ---- open a diagram full screen: native on iOS and Mac; in-page fallback ----
  function openDiagram(el) {
    const svg = el.querySelector('svg').outerHTML
    const title = (el.dataset.kithSource.match(/^\s*title:\s*["']?(.+?)["']?\s*$/m) || [])[1] || document.title || 'Diagram'
    const msg = { type: 'openDiagram', title, svg, dark: groundIsDark() }
    if (window.webkit?.messageHandlers?.kithPage) return window.webkit.messageHandlers.kithPage.postMessage(msg)
    if (window.kithPage?.openDiagram) return window.kithPage.openDiagram(msg)
    window.dispatchEvent(new CustomEvent('kith-open-diagram', { detail: msg }))
  }

  // ---- tell the native host the page's ground, so its own background matches (no flash, no band) ----
  // A styled page with no background of its own gets a white canvas, like a browser's, even in a dark app.
  function ground() {
    const pick = (el) => el && getComputedStyle(el).backgroundColor
    for (const c of [pick(document.body), pick(doc)]) {
      const m = c && c.match(/\d+(\.\d+)?/g)
      if (m && m.length >= 3 && !(m.length > 3 && +m[3] === 0)) return c
    }
    return 'rgb(255, 255, 255)'
  }
  function ready() {
    window.webkit?.messageHandlers?.kithPage?.postMessage({ type: 'ready', ground: ground(), dark: groundIsDark() })
    window.kithPage?.ready?.({ type: 'ready', ground: ground(), dark: groundIsDark() })
  }
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => setTimeout(ready, 0))

  function start() { decideMode(); renderMarkdown(); wrapTables(); ready(); render() }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start()
  // config(dark) is the mermaid config with Kith's theme: the chat's diagram renderer uses it too
  window.kithPageHost = { render, openDiagram, config: hostConfig }
})()
