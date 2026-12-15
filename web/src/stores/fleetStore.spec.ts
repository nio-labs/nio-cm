import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useFleetStore } from './fleetStore'
import { useDeskStore } from './deskStore'

describe('useFleetStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('probes selected desks and runs a matrix command across multiple desks', async () => {
    const deskStore = useDeskStore()
    const mac = deskStore.addDesk({
      name: 'Mac Mini',
      url: 'ws://100.64.0.2:1422/ws',
      token: 'tok-mac',
    })

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input)
      if (url.includes('/api/fleet/probe')) {
        return new Response(
          JSON.stringify({
            ok: true,
            os: url.includes('100.64.0.2') ? 'macos' : 'windows',
            cwd_exists: true,
            is_git_repo: true,
            tools: { playwright: true, vitest: true, cargo: true },
          }),
          { status: 200 }
        )
      }
      if (url.endsWith('/api/fleet/runs') && init?.method === 'POST') {
        return new Response(JSON.stringify({ ok: true }), { status: 200 })
      }
      if (url.endsWith('/api/fleet/exec') && init?.method === 'POST') {
        const body = JSON.parse(String(init.body || '{}'))
        return new Response(
          JSON.stringify({
            ok: true,
            job: {
              job_id: body.job_id,
              status: 'running',
              exit_code: null,
              duration_ms: 0,
              effective_cwd: body.cwd,
              output_tail: '',
            },
          }),
          { status: 200 }
        )
      }
      if (url.includes('/api/fleet/exec/')) {
        return new Response(
          JSON.stringify({
            ok: true,
            job: {
              job_id: 'flt-1',
              status: 'passed',
              exit_code: 0,
              duration_ms: 420,
              effective_cwd: '.',
              output_tail: 'All 10 tests passed',
            },
          }),
          { status: 200 }
        )
      }
      return new Response(JSON.stringify({ ok: true, runs: [] }), { status: 200 })
    })
    vi.stubGlobal('fetch', fetchMock)

    const fleet = useFleetStore()
    await fleet.probeDesks(['local', mac.id], '.')
    expect(fleet.probes['local']?.tools?.playwright).toBe(true)
    expect(fleet.probes[mac.id]?.os).toBe('macos')

    const run = await fleet.launchFleetRun({
      preset: 'playwright',
      deskIds: ['local', mac.id],
      cwd: '.',
      command: 'npx playwright test',
      useWorktree: true,
      warmRunner: true,
    })

    expect(run).not.toBeNull()
    expect(run?.targets).toHaveLength(2)
    expect(run?.targets.every((t) => t.status === 'passed')).toBe(true)
    expect(fleet.runs[0]?.id).toBe(run?.id)
  })
})
