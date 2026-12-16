import { chromium } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const outDir = resolve(__dirname, '../../docs/screenshots')
mkdirSync(outDir, { recursive: true })

const baseUrl = process.env.NIOCM_URL || 'http://127.0.0.1:1422'
const repoDir = resolve(__dirname, '../..').replace(/\\/g, '/')

async function main() {
  const browser = await chromium.launch()
  try {
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      deviceScaleFactor: 1,
    })
    const page = await context.newPage()

    // Rewrite ~ cwd to repoDir for File Explorer & Git Panel screenshots
    await page.route('**/api/files/tree*', (route) => {
      const url = new URL(route.request().url())
      url.searchParams.set('cwd', repoDir)
      route.continue({ url: url.toString() })
    })
    await page.route('**/api/git/*', (route) => {
      const req = route.request()
      if (req.method() === 'GET') {
        const url = new URL(req.url())
        url.searchParams.set('cwd', repoDir)
        route.continue({ url: url.toString() })
      } else {
        route.continue()
      }
    })

    // Seed Tokyo Night dark theme and AGY for screenshot showcase
    await page.addInitScript(() => {
      try {
        localStorage.setItem(
          'niocm_settings',
          JSON.stringify({ terminalTheme: 'tokyo-night', defaultAgent: 'agy' })
        )
      } catch {}
    })

    await page.goto(baseUrl, { waitUntil: 'networkidle' })
    await page.waitForTimeout(1600)

    // Open 1+1 Layout and File Explorer (Quick-Macro & Status Bar is visible by default)
    await page.getByTitle('Workspace Layout Presets').click()
    await page.getByText('1+1', { exact: true }).click()
    await page.getByTitle('More Workspace & Agent Tools').click()
    await page.getByText('Workspace Files').click()
    await page.evaluate(() => {
      document.querySelectorAll('*').forEach((el) => {
        if (el.scrollLeft > 0) el.scrollLeft = 0
      })
      window.scrollTo(0, 0)
    })
    // Wait until every pane finishes starting its shell / agent (no "Starting …" spinner)
    await page.waitForFunction(
      () => !Array.from(document.querySelectorAll('span')).some((el) => /^Starting .*…$/.test(el.textContent?.trim() || '')),
      null,
      { timeout: 15000 }
    ).catch(() => {})
    await page.waitForTimeout(1500)

    await page.screenshot({ path: resolve(outDir, 'workspace.png') })
    console.log('Saved workspace.png')

    // 2. Command Palette (Ctrl+K)
    await page.locator('header').click({ position: { x: 10, y: 10 } })
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('@')
    await page.waitForTimeout(300)
    await page.screenshot({ path: resolve(outDir, 'command-palette.png') })
    console.log('Saved command-palette.png')
    await page.getByPlaceholder(/Type @desk/i).press('Escape')

    // 3. Distributed Fleet Runner
    await page.getByTitle('More Workspace & Agent Tools').click()
    await page.getByText('Distributed Fleet Runner').click()
    await page.waitForTimeout(600)
    await page.screenshot({ path: resolve(outDir, 'fleet-runner.png') })
    console.log('Saved fleet-runner.png')
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // 4. Git Stage & Diff Panel
    await page.getByTitle('More Workspace & Agent Tools').click()
    await page.getByText('Git Stage & Diff').click()
    await page.waitForTimeout(1000)
    await page.screenshot({ path: resolve(outDir, 'git-panel.png') })
    console.log('Saved git-panel.png')
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // 5. Desk Process, Port & Log Inspector (via Tools dropdown)
    await page.getByTitle('More Workspace & Agent Tools').click()
    await page.getByText('Process, Port & Logs').click()
    await page.waitForTimeout(1200)
    await page.screenshot({ path: resolve(outDir, 'desk-inspector.png') })
    console.log('Saved desk-inspector.png')
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    await context.close()

    // 6. Mobile PWA Deck (390x844) with sidebar collapsed for clean mobile deck view
    const mobileContext = await browser.newContext({
      viewport: { width: 390, height: 844 },
      deviceScaleFactor: 2,
    })
    const mobilePage = await mobileContext.newPage()
    await mobilePage.addInitScript(() => {
      try {
        localStorage.setItem(
          'niocm_settings',
          JSON.stringify({ terminalTheme: 'tokyo-night', defaultAgent: 'agy' })
        )
      } catch {}
    })
    await mobilePage.goto(baseUrl, { waitUntil: 'networkidle' })
    await mobilePage.waitForFunction(
      () => !Array.from(document.querySelectorAll('span')).some((el) => /^Starting .*…$/.test(el.textContent?.trim() || '')),
      null,
      { timeout: 15000 }
    ).catch(() => {})
    await mobilePage.waitForTimeout(1500)
    const collapseBtn = mobilePage.getByText('Collapse sidebar')
    if (await collapseBtn.isVisible().catch(() => false)) {
      await collapseBtn.click()
      await mobilePage.waitForTimeout(400)
    }
    await mobilePage.screenshot({ path: resolve(outDir, 'mobile-deck.png') })
    console.log('Saved mobile-deck.png')
    await mobileContext.close()
  } finally {
    await browser.close()
  }
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
