import { defineStore } from 'pinia'
import { ref } from 'vue'
import { useDeskStore } from './deskStore'

export type FleetPresetId = 'playwright' | 'vitest' | 'cargo' | 'build' | 'custom'

export interface FleetPreset {
  id: FleetPresetId
  label: string
  command: string
  tool: string
}

export const FLEET_PRESETS: FleetPreset[] = [
  { id: 'playwright', label: 'Playwright E2E', command: 'npx playwright test', tool: 'playwright' },
  { id: 'vitest', label: 'Vitest', command: 'pnpm test -- --run', tool: 'vitest' },
  { id: 'cargo', label: 'Cargo Test', command: 'cargo test', tool: 'cargo' },
  { id: 'build', label: 'Native Build', command: 'cargo build --release', tool: 'cargo' },
  { id: 'custom', label: 'Custom Command', command: '', tool: '' },
]

export interface FleetProbeResult {
  ok: boolean
  os?: string
  arch?: string
  cwd?: string
  cwd_exists?: boolean
  is_git_repo?: boolean
  tools?: Record<string, boolean>
  error?: string
}

export interface FleetTargetRecord {
  desk_id: string
  desk_name: string
  job_id: string
  command: string
  effective_cwd: string
  status: string
  exit_code: number | null
  duration_ms: number
  output_tail: string
}

export interface FleetRunRecord {
  id: string
  preset: string
  mode: string
  cwd: string
  command: string
  setup_cmd: string
  teardown_cmd: string
  use_worktree: boolean
  warm_runner: boolean
  sync_patch: boolean
  timeout_secs: number
  created_at_ms: number
  targets: FleetTargetRecord[]
}

export interface LaunchFleetOptions {
  preset: FleetPresetId
  deskIds: string[]
  cwd: string
  command: string
  setupCmd?: string
  teardownCmd?: string
  useWorktree?: boolean
  warmRunner?: boolean
  syncPatch?: boolean
  timeoutSecs?: number
  vaultProject?: string
}

export const useFleetStore = defineStore('fleet', () => {
  const deskStore = useDeskStore()
  const runs = ref<FleetRunRecord[]>([])
  const probes = ref<Record<string, FleetProbeResult>>({})
  const loadingRuns = ref(false)
  const probing = ref(false)
  const running = ref(false)
  const error = ref('')

  async function loadRuns() {
    loadingRuns.value = true
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/fleet/runs'))
      const data = await res.json()
      if (data?.ok && Array.isArray(data.runs)) {
        runs.value = data.runs
      }
    } catch (e: any) {
      error.value = e?.message || 'Failed to load fleet runs'
    } finally {
      loadingRuns.value = false
    }
  }

  async function probeDesks(deskIds: string[], cwd: string) {
    probing.value = true
    error.value = ''
    try {
      await Promise.all(
        deskIds.map(async (deskId) => {
          try {
            const url = deskStore.deskHttpUrl(
              deskId,
              `/api/fleet/probe?cwd=${encodeURIComponent(cwd || '.')}`
            )
            const res = await fetch(url)
            const data = await res.json()
            probes.value[deskId] = data
          } catch (e: any) {
            probes.value[deskId] = {
              ok: false,
              error: e?.message || 'Unreachable',
            }
          }
        })
      )
    } finally {
      probing.value = false
    }
  }

  async function persistRun(run: FleetRunRecord) {
    try {
      await fetch(deskStore.deskHttpUrl('local', '/api/fleet/runs'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ run }),
      })
    } catch {}
  }

  async function syncPatchToDesks(deskIds: string[], cwd: string): Promise<void> {
    const remotes = deskIds.filter((id) => id !== 'local')
    if (!remotes.length) return
    const expRes = await fetch(
      deskStore.deskHttpUrl('local', `/api/git/patch-export?cwd=${encodeURIComponent(cwd)}`)
    )
    const expData = await expRes.json()
    if (!expData?.ok) return
    const patch = expData.patch || ''
    const untracked = Array.isArray(expData.untracked) ? expData.untracked : []
    if (!patch.trim() && untracked.length === 0) return

    await Promise.all(
      remotes.map(async (deskId) => {
        await fetch(deskStore.deskHttpUrl(deskId, '/api/git/patch-apply'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            cwd,
            create_worktree: false,
            reset_clean: true,
            patch,
            untracked,
          }),
        })
      })
    )
  }

  async function launchFleetRun(opts: LaunchFleetOptions): Promise<FleetRunRecord | null> {
    const cmd = opts.command.trim()
    if (!cmd || !opts.deskIds.length) return null

    running.value = true
    error.value = ''
    const runId = `fleet-${Date.now()}`
    const cwd = opts.cwd.trim() || '.'

    const run: FleetRunRecord = {
      id: runId,
      preset: opts.preset,
      mode: 'matrix',
      cwd,
      command: cmd,
      setup_cmd: opts.setupCmd?.trim() || '',
      teardown_cmd: opts.teardownCmd?.trim() || '',
      use_worktree: Boolean(opts.useWorktree),
      warm_runner: Boolean(opts.warmRunner),
      sync_patch: Boolean(opts.syncPatch),
      timeout_secs: opts.timeoutSecs ?? 900,
      created_at_ms: Date.now(),
      targets: opts.deskIds.map((deskId) => ({
        desk_id: deskId,
        desk_name: deskStore.desks.find((d) => d.id === deskId)?.name || deskId,
        job_id: `${runId}-${deskId}`,
        command: cmd,
        effective_cwd: cwd,
        status: opts.syncPatch && deskId !== 'local' ? 'syncing' : 'running',
        exit_code: null,
        duration_ms: 0,
        output_tail: '',
      })),
    }

    runs.value = [run, ...runs.value.filter((r) => r.id !== run.id)].slice(0, 50)
    await persistRun(run)

    try {
      if (opts.syncPatch) {
        await syncPatchToDesks(opts.deskIds, cwd)
      }

      // Dispatch /api/fleet/exec across all selected Desks in parallel
      await Promise.all(
        run.targets.map(async (target) => {
          target.status = 'running'
          try {
            const res = await fetch(deskStore.deskHttpUrl(target.desk_id, '/api/fleet/exec'), {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({
                job_id: target.job_id,
                cwd,
                command: cmd,
                setup_cmd: run.setup_cmd || undefined,
                teardown_cmd: run.teardown_cmd || undefined,
                use_worktree: run.use_worktree,
                warm_runner: run.warm_runner,
                timeout_secs: run.timeout_secs,
                vault_project: opts.vaultProject?.trim() || undefined,
              }),
            })
            const data = await res.json()
            if (!res.ok || !data?.ok) {
              target.status = 'failed'
              target.output_tail = data?.error || `HTTP ${res.status}`
            }
          } catch (e: any) {
            target.status = 'failed'
            target.output_tail = e?.message || 'Failed to dispatch to Desk'
          }
        })
      )

      // Poll active targets until all finish
      const isTerminal = (s: string) =>
        ['passed', 'failed', 'timed_out', 'aborted'].includes(s)

      while (run.targets.some((t) => !isTerminal(t.status))) {
        await new Promise((r) => setTimeout(r, 800))
        await Promise.all(
          run.targets
            .filter((t) => !isTerminal(t.status))
            .map(async (target) => {
              try {
                const res = await fetch(
                  deskStore.deskHttpUrl(
                    target.desk_id,
                    `/api/fleet/exec/${encodeURIComponent(target.job_id)}`
                  )
                )
                const data = await res.json()
                if (data?.ok && data.job) {
                  target.status = data.job.status
                  target.exit_code = data.job.exit_code ?? null
                  target.duration_ms = data.job.duration_ms ?? 0
                  target.effective_cwd = data.job.effective_cwd || target.effective_cwd
                  target.output_tail = data.job.output_tail || target.output_tail
                }
              } catch {
                // Transient poll failure; keep waiting until aborted or Desk recovers
              }
            })
        )
      }

      await persistRun(run)
      return run
    } catch (e: any) {
      error.value = e?.message || 'Fleet run failed'
      await persistRun(run)
      return run
    } finally {
      running.value = false
    }
  }

  async function abortRun(run: FleetRunRecord) {
    await Promise.all(
      run.targets.map(async (target) => {
        try {
          await fetch(
            deskStore.deskHttpUrl(
              target.desk_id,
              `/api/fleet/exec/${encodeURIComponent(target.job_id)}/abort`
            ),
            { method: 'POST' }
          )
        } catch {}
      })
    )
  }

  return {
    runs,
    probes,
    loadingRuns,
    probing,
    running,
    error,
    loadRuns,
    probeDesks,
    launchFleetRun,
    abortRun,
  }
})
