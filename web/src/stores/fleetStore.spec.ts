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

  it('plans shard commands, retries only failed shards, and collects SHA-256 artifacts', async () => {
    const deskStore = useDeskStore()
    const linux = deskStore.addDesk({
      name: 'Linux Box',
      url: 'ws://100.64.0.3:1422/ws',
      token: 'tok-lin',
    })

    let execCount = 0
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input)
        if (url.includes('/api/fleet/shards/plan')) {
          return new Response(
            JSON.stringify({
              ok: true,
              shards: [
                { desk_id: 'local', command: 'npx playwright test --shard=1/2' },
                { desk_id: linux.id, command: 'npx playwright test --shard=2/2' },
              ],
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/fleet/exec') && !url.includes('/api/fleet/exec/') && init?.method === 'POST') {
          execCount++
          const body = JSON.parse(String(init.body || '{}'))
          return new Response(
            JSON.stringify({ ok: true, job: { job_id: body.job_id, status: 'running' } }),
            { status: 200 }
          )
        }
        if (url.includes('/api/fleet/exec/')) {
          const isFailedFirstPass = url.includes('100.64.0.3') && execCount <= 2
          return new Response(
            JSON.stringify({
              ok: true,
              job: {
                job_id: 'x',
                status: isFailedFirstPass ? 'failed' : 'passed',
                exit_code: isFailedFirstPass ? 1 : 0,
                duration_ms: 150,
                effective_cwd: '.',
                output_tail: isFailedFirstPass ? 'Assertion failed' : 'ok',
              },
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/fleet/artifacts/collect')) {
          return new Response(
            JSON.stringify({
              ok: true,
              files: [
                {
                  run_id: 'r1',
                  desk_id: 'local',
                  rel_path: 'test-results/shot.png',
                  kind: 'screenshot',
                  size_bytes: 128,
                  sha256: 'a'.repeat(64),
                },
              ],
            }),
            { status: 200 }
          )
        }
        return new Response(JSON.stringify({ ok: true }), { status: 200 })
      })
    )

    const fleet = useFleetStore()
    const run = await fleet.launchFleetRun({
      preset: 'playwright',
      mode: 'shard',
      deskIds: ['local', linux.id],
      cwd: '.',
      command: 'npx playwright test',
    })

    expect(run?.targets[0]?.command).toBe('npx playwright test --shard=1/2')
    expect(run?.targets[1]?.status).toBe('failed')

    await fleet.retryFailedTargets(run!)
    expect(execCount).toBe(3)
    expect(run?.targets.every((t) => t.status === 'passed')).toBe(true)

    const arts = await fleet.collectArtifacts(run!)
    expect(arts.length).toBeGreaterThanOrEqual(1)
    expect(arts[0]?.sha256).toHaveLength(64)
  })

  it('aggregates load/GPU metrics and prunes retention', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input)
        if (url.includes('/api/fleet/metrics/aggregate')) {
          return new Response(
            JSON.stringify({
              ok: true,
              summary: {
                total_desks: 2,
                total_rps: 200.5,
                avg_p95_ms: 50,
                max_p99_ms: 110,
                avg_error_rate: 0,
                total_tok_s: 110,
              },
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/fleet/retention/prune')) {
          return new Response(
            JSON.stringify({ ok: true, pruned_runs: 2, pruned_dirs: 1, freed_bytes: 1024 }),
            { status: 200 }
          )
        }
        return new Response(JSON.stringify({ ok: true, runs: [] }), { status: 200 })
      })
    )

    const fleet = useFleetStore()
    const summary = await fleet.aggregateRunMetrics({
      id: 'flt-m1',
      preset: 'load',
      mode: 'matrix',
      cwd: '.',
      command: 'k6 run load.js',
      setup_cmd: '',
      teardown_cmd: '',
      use_worktree: false,
      warm_runner: false,
      sync_patch: false,
      timeout_secs: 60,
      created_at_ms: Date.now(),
      targets: [],
    })
    expect(summary?.total_rps).toBe(200.5)
    expect(summary?.total_tok_s).toBe(110)

    const pruned = await fleet.pruneRetention(20, 7)
    expect(pruned?.pruned_runs).toBe(2)
  })

  it('auto-parses collected report artifacts and schedules nightly cron jobs', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input)
        if (url.includes('/api/fleet/artifacts/collect')) {
          return new Response(
            JSON.stringify({
              ok: true,
              files: [
                {
                  run_id: 'r-rep',
                  desk_id: 'local',
                  rel_path: 'playwright-report/results.json',
                  kind: 'report',
                  size_bytes: 50,
                  sha256: 'b'.repeat(64),
                },
              ],
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/fleet/artifacts/download')) {
          return new Response('{"suites":[]}', { status: 200 })
        }
        if (url.includes('/api/fleet/report/parse')) {
          return new Response(
            JSON.stringify({
              ok: true,
              summary: {
                passed: 4,
                failed: 1,
                flaky: 1,
                skipped: 0,
                total: 6,
                failures: [{ name: 'auth > login', message: 'timeout', duration_ms: 500, tag: 'flaky' }],
              },
            }),
            { status: 200 }
          )
        }
        if (url.includes('/api/cron')) {
          return new Response(JSON.stringify({ ok: true }), { status: 200 })
        }
        return new Response(JSON.stringify({ ok: true }), { status: 200 })
      })
    )

    const fleet = useFleetStore()
    await fleet.collectArtifacts({
      id: 'r-rep',
      preset: 'playwright',
      mode: 'matrix',
      cwd: '.',
      command: 'npx playwright test',
      setup_cmd: '',
      teardown_cmd: '',
      use_worktree: false,
      warm_runner: false,
      sync_patch: false,
      timeout_secs: 60,
      created_at_ms: Date.now(),
      targets: [
        {
          desk_id: 'local',
          desk_name: 'local',
          job_id: 'j1',
          command: 'npx playwright test',
          effective_cwd: '.',
          status: 'failed',
          exit_code: 1,
          duration_ms: 100,
          output_tail: '',
        },
      ],
    })
    expect(fleet.reportsByRun['r-rep']?.passed).toBe(4)
    expect(fleet.reportsByRun['r-rep']?.failures[0]?.tag).toBe('flaky')

    const scheduled = await fleet.scheduleNightlyCron('npx playwright test', '.', 'playwright')
    expect(scheduled).toBe(true)
  })
})
