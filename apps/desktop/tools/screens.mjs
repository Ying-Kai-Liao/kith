// Screenshots the dev galleries (tokens.html, components.html) with headless Chromium, for CI
// (.github/workflows/screens.yml): each at 1280 wide and at the 260 px sidebar (?narrow), light and dark.
// Playwright is not a dependency: the job installs it with `npm i --no-save playwright`.
// Usage (from apps/desktop): node tools/screens.mjs <out-dir>
import { spawn } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { chromium } from 'playwright'

const out = resolve(process.argv[2] ?? 'screens')
mkdirSync(out, { recursive: true })
const port = 5199
const base = `http://localhost:${port}`

const vite = spawn('npx', ['vite', '--config', 'vite.tokens.config.ts', '--port', String(port), '--strictPort'], { stdio: 'inherit' })
const stop = () => vite.kill()
process.on('exit', stop)

async function waitForServer() {
  for (let i = 0; i < 60; i++) {
    try {
      if ((await fetch(`${base}/tokens.html`)).ok) return
    } catch {}
    await new Promise((r) => setTimeout(r, 1000))
  }
  throw new Error('vite did not start')
}

// The second of your two short messages goes half under the header (the transcript is masked there).
// The Details page's Connect on the Slack row, then wait for the row to settle.
async function tapConnect(page) {
  const row = page.locator('.kith-tool', { hasText: 'Slack' })
  await row.getByRole('button', { name: 'Connect' }).click()
  await page.waitForTimeout(600)
}

async function scrollChat(page) {
  await page.waitForSelector('.working-now')
  // The markdown below keeps laying out for a moment, so aim again until it holds still.
  for (let i = 0; i < 4; i++) {
    await page.waitForTimeout(500)
    await page.locator('.transcript').evaluate((el) => {
      const bubble = el.querySelectorAll('.message.user .bubble')[1]
      if (bubble) el.scrollTop += bubble.getBoundingClientRect().top - el.getBoundingClientRect().top - 80
    })
  }
  await page.waitForTimeout(300)
}

// At the top of the chat, hover the second short message of yours (its toolbar sits over the first one's line), then the
// first (its toolbar sits in the room under the header).
async function hoverChat(page, shoot) {
  // The end of the chat: the newest message must sit clear of the running bar's fade.
  await page.locator('.transcript').evaluate((el) => { el.scrollTop = el.scrollHeight })
  await page.waitForTimeout(300)
  await shoot('chat-bottom')
  await page.locator('.transcript').evaluate((el) => { el.scrollTop = 0 })
  await page.waitForTimeout(300)
  await page.locator('.message.user').nth(1).hover()
  await page.waitForTimeout(300)
  await shoot('chat-hover')
  await page.locator('.message.user').first().hover()
  await page.waitForTimeout(300)
  await shoot('chat-hover-first')
}

// The room project (the Ship room on the demo host): wait for its chip, then open the sheet, pick another project for
// the confirm, or open Details for its Project row.
async function roomChip(page) {
  await page.waitForSelector('.place-chip')
  await page.waitForTimeout(400)
}
async function roomSheet(page) {
  await roomChip(page)
  await page.locator('.place-chip').click()
  await page.waitForSelector('.place-row >> text=run-club-site')
  await page.waitForTimeout(400)
}
async function roomConfirm(page) {
  await roomSheet(page)
  await page.locator('.place-row', { hasText: 'run-club-site' }).click()
  await page.waitForSelector('.dialog.shown')
  await page.waitForTimeout(300)
}
async function roomDetails(page) {
  await roomChip(page)
  await page.locator('.title-pill').click()
  await page.waitForSelector('.room-project-row')
  await page.waitForTimeout(400)
}

// Types a new name and saves: the fake host refuses, so the dialog shows its reason.
async function renameError(page) {
  await page.waitForTimeout(400)
  await page.getByRole('textbox').fill('Studio Mac 2')
  await page.getByRole('button', { name: 'Save' }).click()
  await page.getByText("Couldn't rename").waitFor()
}

const pages = [
  { name: 'tokens', path: '/tokens.html', widths: { wide: 1280 } },
  { name: 'components', path: '/components.html', widths: { wide: 1280, narrow: 260 } },
  // Add people, Share with <name>, the agent's Share with faces, the cards in a person chat and the person view.
  { name: 'people', path: '/people.html', widths: { wide: 1400 } },
  { name: 'keys', path: '/keys.html', widths: { wide: 1280 } },
  // The Connect card in every state: waiting (sign-in and grant), connecting, connected, failed (and offline), not now.
  { name: 'connect', path: '/connect.html', widths: { wide: 720 } },
  // Settings › Account's Switch account card: two accounts with Add account; one that ran out and a failed switch; no Add row.
  { name: 'switch-account', path: '/switch.html', widths: { wide: 720 } },
  // Settings › Account's "Your name" card: with a name, without one, editing, and a failed save; then the web app's
  // account menu that holds it, also at a phone's width.
  { name: 'your-name', path: '/your-name.html', widths: { wide: 600 }, height: 560 },
  ...['none', 'editing', 'failed'].map((s) => ({ name: `your-name-${s}`, path: `/your-name.html?s=${s}`, widths: { wide: 600 }, height: 560, prepare: (page) => page.waitForTimeout(800) })),
  ...['named', 'editing', 'failed'].map((s) => ({ name: `your-name-web-${s}`, path: `/your-name.html?web&s=${s}`, widths: { wide: 480, phone: 375 }, height: 420, prepare: (page) => page.waitForTimeout(800) })),
  // The agent Access tab's Give it a key sheet: saved keys by service, none left, a failed grant, and Add a new key.
  { name: 'give-key', path: '/give-key.html', widths: { wide: 1100 } },
  // Settings > Shared with you: the list of sharers, a sharer's page, and the page with the Try again alert.
  { name: 'shared', path: '/shared.html', widths: { wide: 1280 } },
  // Settings › Chat's Hidden agents row, and its sheet on one Mac, on two (one offline) and empty.
  { name: 'hidden', path: '/hidden.html', widths: { wide: 640 } },
  // Settings › Account › Your devices' Rename… dialog: the current name filled in; then a refused save, which keeps it open with the reason.
  { name: 'rename-computer', path: '/rename.html', widths: { wide: 720 }, prepare: (page) => page.waitForTimeout(400) },
  { name: 'rename-computer-error', path: '/rename.html?s=error', widths: { wide: 720 }, prepare: renameError },
  // Settings › Account's Delete account card: an owner's question, the shortest one, the wait, and each result.
  ...['owner', 'plain', 'busy', 'failed', 'unsure', 'done'].map((s) => ({ name: `delete-account-${s}`, path: `/delete-account.html?s=${s}`, widths: { wide: 720 }, prepare: (page) => page.waitForTimeout(400) })),
  // A group room's catch-up line: the offer (and 100+), writing, written, failed and the usage refusal.
  { name: 'catchup', path: '/catchup.html', widths: { wide: 760 } },
  { name: 'work', path: '/work.html', widths: { wide: 1280 } },
  // New chat's model picker over fixtures: the list with its effort column, and a search across engines.
  { name: 'model-picker', path: '/model-picker.html?s=open', widths: { wide: 760, narrow: 420 } },
  { name: 'model-picker-search', path: '/model-picker.html?s=search', widths: { wide: 760 } },
  // The Feed in the main pane: asks first, then posts of every kind, and the empty Feed.
  { name: 'feed', path: '/feed.html', widths: { wide: 1280 } },
  // The agent Details panel (inspector width) on an agent with connectors and skills, the Details tab.
  { name: 'details', path: '/details.html', widths: { wide: 340 } },
  // Its Connectors and skills section when the agent has neither, when kith read neither, and when the host did not answer.
  { name: 'details-empty', path: '/details.html?scene=empty', widths: { wide: 340 } },
  { name: 'details-error', path: '/details.html?scene=error', widths: { wide: 340 } },
  // The Mac chat while an agent works on a long shell command (the real app on the demo host, `?chat`): the transcript
  // scrolled so a bubble sits under the header, the running bar, the sidebar's working row; then the hover toolbar.
  { name: 'chat', path: '/chat.html?chat&system', widths: { wide: 1280 }, height: 900, prepare: scrollChat, extra: hoverChat },
  // Edit group as the owner: People with you, a joined person, a waiting invite and one that ran out, then Add Person.
  { name: 'group-editor', path: '/group-editor.html', widths: { wide: 420 }, height: 900 },
  // A group's roles and routines (owner): group info, a role nobody holds, the new routine sheet, a routine's page, the role sheet.
  { name: 'group-routines', path: '/group-routines.html', widths: { wide: 340 }, height: 900 },
  { name: 'group-routines-nobody', path: '/group-routines.html?scene=nobody', widths: { wide: 340 }, height: 900 },
  { name: 'group-routines-sheet', path: '/group-routines.html?scene=sheet', widths: { wide: 700 }, height: 900 },
  { name: 'group-routines-page', path: '/group-routines.html?scene=page', widths: { wide: 700 }, height: 900 },
  { name: 'group-routines-role', path: '/group-routines.html?scene=role', widths: { wide: 700 }, height: 900 },
  { name: 'group-routines-chat', path: '/group-routines.html?scene=chat', widths: { wide: 560 }, height: 400 },
  { name: 'details-down', path: '/details.html?scene=down', widths: { wide: 340 } },
  // The room project: with a pick, without one, the sheet, the confirm and the Details row.
  { name: 'room-project', path: '/chat.html?system&roomproject=pick', widths: { wide: 1280 }, height: 900, prepare: roomChip },
  { name: 'room-project-none', path: '/chat.html?system&roomproject=none', widths: { wide: 1280 }, height: 900, prepare: roomChip },
  { name: 'room-project-missing', path: '/chat.html?system&roomproject=missing', widths: { wide: 1280 }, height: 900, prepare: roomChip },
  { name: 'room-project-sheet', path: '/chat.html?system&roomproject=pick', widths: { wide: 1280 }, height: 900, prepare: roomSheet },
  { name: 'room-project-confirm', path: '/chat.html?system&roomproject=pick', widths: { wide: 1280 }, height: 900, prepare: roomConfirm },
  { name: 'room-project-details', path: '/chat.html?system&roomproject=none', widths: { wide: 1280 }, height: 900, prepare: roomDetails },
  // Connections: eight rows (six and See all), then a Composio row after Connect: waiting for the browser, and failed.
  { name: 'details-many', path: '/details.html?scene=many', widths: { wide: 340 } },
  { name: 'details-connecting', path: '/details.html?scene=connecting', widths: { wide: 340 }, prepare: tapConnect },
  { name: 'details-connect-failed', path: '/details.html?scene=failed', widths: { wide: 340 }, prepare: tapConnect },
]

try {
  await waitForServer()
  const browser = await chromium.launch()
  for (const scheme of ['light', 'dark']) {
    for (const p of pages) {
      for (const [label, width] of Object.entries(p.widths)) {
        const ctx = await browser.newContext({ viewport: { width, height: p.height ?? 900 }, colorScheme: scheme })
        const page = await ctx.newPage()
        const errors = []
        page.on('pageerror', (e) => errors.push(e.message))
        page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
        await page.goto(`${base}${p.path}${label === 'narrow' ? '?narrow' : ''}`, { waitUntil: 'networkidle' })
        await page.evaluate(() => document.fonts.ready)
        if (p.prepare) await p.prepare(page)
        // A page that threw paints nothing yet still screenshots; fail it rather than ship a blank shot.
        if (!(await page.evaluate(() => document.body.innerText.trim()))) throw new Error(`${p.name} (${scheme}) painted no text: ${errors.join(' | ')}`)
        // The gallery scrolls inside #root, so grow the viewport to the content to capture all of it.
        const height = await page.evaluate(() => document.getElementById('root')?.firstElementChild?.scrollHeight ?? 900)
        // The chat page is a window, not a gallery: it keeps the height it asks for, so the transcript scrolls.
        if (!p.height) await page.setViewportSize({ width, height: Math.min(Math.max(height, 900), 16000) })
        await page.screenshot({ path: `${out}/desktop-${p.name}-${label}-${scheme}.png` })
        await p.extra?.(page, (name) => page.screenshot({ path: `${out}/desktop-${name}-${label}-${scheme}.png` }))
        // The people gallery also gives each scene its own shot (every `data-shot` element).
        if (p.name === 'people' || p.name === 'catchup') {
          for (const el of await page.locator('[data-shot]').all()) {
            await el.screenshot({ path: `${out}/desktop-${p.name}-${await el.getAttribute('data-shot')}-${scheme}.png` })
          }
        }
        await ctx.close()
      }
    }
  }
  await browser.close()
} finally {
  stop()
}
