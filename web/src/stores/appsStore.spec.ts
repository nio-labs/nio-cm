import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useAppsStore } from './appsStore'

describe('useAppsStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('loads/saves per-desk app stream config and launches/controls windows', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input)
        if (url.includes('/api/apps/config') && init?.method === 'POST') {
          return new Response(
            JSON.stringify({ ok: true, config: JSON.parse(String(init.body)) }),
            { status: 200 }
          )
        }
        if (url.includes('/api/apps/installed')) {
          return new Response(
            JSON.stringify({
              ok: true,
              apps: [{ id: 'win-code', name: 'Visual Studio Code', exec_path: 'code.lnk', os: 'windows' }],
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/apps/windows')) {
          return new Response(
            JSON.stringify({
              ok: true,
              allow_input: true,
              windows: [{ window_id: '12345', title: 'main.rs - VS Code', process: 'Code', pid: 42 }],
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/apps/launch')) {
          return new Response(
            JSON.stringify({
              ok: true,
              window: { window_id: '12345', title: 'main.rs - VS Code', process: 'Code', pid: 42 },
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/apps/control')) {
          return new Response(JSON.stringify({ ok: true }), { status: 200 })
        }
        return new Response(JSON.stringify({ ok: true }), { status: 200 })
      })
    )

    const apps = useAppsStore()
    const saved = await apps.saveConfig({
      enabled: true,
      allow_launch: true,
      allow_input: true,
      max_fps: 15,
      jpeg_quality: 75,
      allowed_apps: ['code'],
    })
    expect(saved).toBe(true)
    expect(apps.config.enabled).toBe(true)

    await apps.fetchInstalledApps('local', 'code')
    expect(apps.installedApps[0]?.name).toBe('Visual Studio Code')

    const launched = await apps.launchApp('local', 'win-code')
    expect(launched?.window?.window_id).toBe('12345')

    const focused = await apps.controlWindow('local', '12345', 'focus')
    expect(focused).toBe(true)
  })
})
