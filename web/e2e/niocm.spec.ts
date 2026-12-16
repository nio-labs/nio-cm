import { test, expect } from '@playwright/test'

test.describe('NioCM E2E Smoke', () => {
  test('renders NioCM shell, opens Command Palette (Ctrl+K), Fleet Runner, and QuickSearch (Ctrl+P/H)', async ({
    page,
  }) => {
    await page.goto('/')
    await expect(page).toHaveTitle(/NioCM/i)

    // Open Command Palette via Ctrl+K
    await page.keyboard.press('Control+k')
    await expect(page.getByPlaceholder(/Type @desk/i)).toBeVisible()

    // Open Distributed Fleet Runner from Command Palette
    await page.getByText('Open Distributed Fleet Runner').click()
    await expect(page.getByText('Distributed Fleet Runner')).toBeVisible()
    await expect(page.getByRole('button', { name: /Playwright E2E/i })).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // Open QuickSearch File Finder via Ctrl+P
    await page.keyboard.press('Control+p')
    await expect(page.getByPlaceholder(/Fuzzy find file/i)).toBeVisible()
    await page.keyboard.press('Escape')

    // Open Cross-Desk Command History via Ctrl+H
    await page.keyboard.press('Control+h')
    await expect(page.getByPlaceholder(/Search commands across all Desks/i)).toBeVisible()
    await page.keyboard.press('Escape')

    // Open Desk Apps & Window Control from Command Palette
    await page.keyboard.press('Control+k')
    await page.getByText('Open Desk Apps & Window Control').click()
    await expect(page.getByText('Desk Apps & Window Control')).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // Open Global Code Search via Ctrl+Shift+F
    await page.keyboard.press('Control+Shift+F')
    await expect(page.getByPlaceholder(/Search text across workspace files/i)).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // Open Git Stage & Diff Panel from Command Palette
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Git')
    await page.getByText('Open Git Stage & Diff Panel').click()
    await expect(page.getByText('Git Stage & Diff Panel')).toBeVisible()
    await page.keyboard.press('Escape')

    // Open Desk Process, Port & Log Inspector from Command Palette
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Inspector')
    await page.getByText('Open Desk Process, Port & Log Inspector').click()
    await expect(page.getByText('Desk Process, Port & Log Inspector')).toBeVisible()
    await page.keyboard.press('Escape')

    // Toggle Workspace File Explorer and open Project Scripts & Compose Launcher
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Explorer')
    await page.getByText('Toggle Workspace File Explorer').click()
    await expect(page.getByText('Workspace Files')).toBeVisible()
    await page.getByTitle('Close Explorer').click()

    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Launcher')
    await page.getByText('Open Project Scripts & Compose Launcher').click()
    await expect(page.getByText('Project Scripts & Compose Launcher')).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // Open Keyboard Shortcuts (Ctrl+/) and Quick-Start Wizard
    await page.keyboard.press('Control+/')
    await expect(page.getByText('Keyboard Shortcuts & Keybindings (Ctrl+/)')).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Quick-Start')
    await page.getByText('Open Quick-Start & Desk Readiness Wizard').click()
    await expect(page.getByText('Quick-Start & Desk Readiness')).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()

    // Toggle Pinned Quick-Macro Bar from Command Palette
    await page.getByTitle('Hide Quick-Macro Bar').click()
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Macro')
    await page.getByText('Toggle Pinned Quick-Macro Bar').click()
    await expect(page.getByText('Macros', { exact: true }).last()).toBeVisible()
  })

  test('renders collapsible folder tree in Workspace Files and auto-expands on filter', async ({
    page,
  }) => {
    await page.route('**/api/files/tree*', (route) => {
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: true,
          files: ['README.md', 'src/main.ts', 'src/components/AppModal.vue'],
        }),
      })
    })

    await page.goto('/')
    await page.keyboard.press('Control+k')
    await page.getByPlaceholder(/Type @desk/i).fill('Explorer')
    await page.getByText('Toggle Workspace File Explorer').click()

    await expect(page.getByText('Workspace Files')).toBeVisible()
    // Top-level folder 'src' and root file 'README.md' visible; nested 'AppModal.vue' collapsed
    await expect(page.getByRole('button', { name: 'src', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'README.md', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'AppModal.vue', exact: true })).toHaveCount(0)

    // Expand 'src' -> 'components' -> 'AppModal.vue'
    await page.getByRole('button', { name: 'src', exact: true }).click()
    await expect(page.getByRole('button', { name: 'components', exact: true })).toBeVisible()
    await page.getByRole('button', { name: 'components', exact: true }).click()
    await expect(page.getByRole('button', { name: 'AppModal.vue', exact: true })).toBeVisible()

    // Collapse 'src', then filter to auto-expand matching nested file
    await page.getByRole('button', { name: 'src', exact: true }).click()
    await expect(page.getByRole('button', { name: 'AppModal.vue', exact: true })).toHaveCount(0)
    await page.getByPlaceholder(/Filter files/i).fill('AppModal')
    await expect(page.getByRole('button', { name: 'AppModal.vue', exact: true })).toBeVisible()
  })
})
