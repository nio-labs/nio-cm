import { defineStore } from 'pinia'
import { ref } from 'vue'
import { useDeskStore } from './deskStore'

export type FleetPresetId = 'playwright' | 'vitest' | 'cargo' | 'build' | 'load' | 'gpu_eval' | 'custom'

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
  { id: 'load', label: 'Load Test (k6)', command: 'k6 run load.js', tool: 'k6' },
  { id: 'gpu_eval', label: 'GPU Eval Sweep', command: 'ollama run llama3.2 "benchmark"', tool: 'ollama' },
  { id: 'custom', label: 'Custom Command', command: '', tool: '' },
]

export interface AggregateMetricsSummary {
  total_desks: number
  total_rps: number
  avg_p95_ms: number
  max_p99_ms: number
  avg_error_rate: number
  total_tok_s: number
}

export interface ParsedTestFailure {
  name: string
  message: string
  duration_ms: number
  tag: 'flaky' | 'os_specific' | 'new_regression' | string
}

export interface ParsedReportSummary {
  passed: number
  failed: number
  flaky: number
  skipped: number
  total: number
  failures: ParsedTestFailure[]
}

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

export type FleetMode = 'matrix' | 'shard'

export interface FleetArtifactEntry {
  run_id: string
  desk_id: string
  rel_path: string
  kind: string
  size_bytes: number
  sha256: string
}

export interface LaunchFleetOptions {
  preset: FleetPresetId
  mode?: FleetMode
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
  const artifactsByRun = ref<Record<string, FleetArtifactEntry[]>>({})
  const metricsByRun = ref<Record<string, AggregateMetricsSummary>>({})
  const reportsByRun = ref<Record<string, ParsedReportSummary>>({})
  const loadingRuns = ref(false)
  const probing = ref(false)
  const running = ref(false)
  const collectingArtifacts = ref(false)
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
    const mode: FleetMode = opts.mode || 'matrix'

    let perDeskCmd: Record<string, string> = {}
    if (mode === 'shard') {
      try {
        const planRes = await fetch(deskStore.deskHttpUrl('local', '/api/fleet/shards/plan'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ command: cmd, desk_ids: opts.deskIds }),
        })
        const planData = await planRes.json()
        if (planData?.ok && Array.isArray(planData.shards)) {
          for (const s of planData.shards) {
            perDeskCmd[s.desk_id] = s.command
          }
        }
      } catch {
        const total = opts.deskIds.length
        opts.deskIds.forEach((id, i) => {
          perDeskCmd[id] = `${cmd} --shard=${i + 1}/${total}`
        })
      }
    }

    const run: FleetRunRecord = {
      id: runId,
      preset: opts.preset,
      mode,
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
        command: perDeskCmd[deskId] || cmd,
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

      await dispatchAndPollTargets(run, run.targets, opts.vaultProject)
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

  async function dispatchAndPollTargets(
    run: FleetRunRecord,
    targets: FleetTargetRecord[],
    vaultProject?: string
  ) {
    await Promise.all(
      targets.map(async (target) => {
        target.status = 'running'
        target.exit_code = null
        try {
          const res = await fetch(deskStore.deskHttpUrl(target.desk_id, '/api/fleet/exec'), {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
              job_id: target.job_id,
              cwd: run.cwd,
              command: target.command,
              setup_cmd: run.setup_cmd || undefined,
              teardown_cmd: run.teardown_cmd || undefined,
              use_worktree: run.use_worktree,
              warm_runner: run.warm_runner,
              timeout_secs: run.timeout_secs,
              vault_project: vaultProject?.trim() || undefined,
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

    const isTerminal = (s: string) =>
      ['passed', 'failed', 'timed_out', 'aborted'].includes(s)

    while (targets.some((t) => !isTerminal(t.status))) {
      await new Promise((r) => setTimeout(r, 800))
      await Promise.all(
        targets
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
            } catch {}
          })
      )
    }
  }

  async function retryFailedTargets(run: FleetRunRecord) {
    const failed = run.targets.filter((t) => t.status !== 'passed')
    if (!failed.length) return
    running.value = true
    error.value = ''
    const retrySuffix = Date.now().toString(36)
    for (const t of failed) {
      t.job_id = `${run.id}-${t.desk_id}-r${retrySuffix}`
    }
    try {
      await dispatchAndPollTargets(run, failed)
      await persistRun(run)
    } finally {
      running.value = false
    }
  }

  async function collectArtifacts(run: FleetRunRecord, paths: string[] = []) {
    collectingArtifacts.value = true
    try {
      const collected: FleetArtifactEntry[] = []
      await Promise.all(
        run.targets.map(async (t) => {
          try {
            const res = await fetch(
              deskStore.deskHttpUrl(t.desk_id, '/api/fleet/artifacts/collect'),
              {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({
                  run_id: run.id,
                  desk_id: t.desk_id,
                  cwd: t.effective_cwd || run.cwd,
                  paths,
                }),
              }
            )
            const data = await res.json()
            if (data?.ok && Array.isArray(data.files)) {
              collected.push(...data.files)
            }
          } catch {}
        })
      )
      artifactsByRun.value[run.id] = collected
      await parseCollectedReports(run, collected)
      return collected
    } finally {
      collectingArtifacts.value = false
    }
  }

  async function parseCollectedReports(run: FleetRunRecord, artifacts: FleetArtifactEntry[]) {
    const reports = artifacts.filter((a) => a.kind === 'report')
    if (!reports.length) return
    const merged: ParsedReportSummary = {
      passed: 0,
      failed: 0,
      flaky: 0,
      skipped: 0,
      total: 0,
      failures: [],
    }
    for (const rep of reports) {
      try {
        const dlRes = await fetch(
          deskStore.deskHttpUrl(
            rep.desk_id,
            `/api/fleet/artifacts/download?run_id=${encodeURIComponent(rep.run_id)}&desk_id=${encodeURIComponent(rep.desk_id)}&path=${encodeURIComponent(rep.rel_path)}`
          )
        )
        if (!dlRes.ok) continue
        const raw = await dlRes.text()
        const format = rep.rel_path.toLowerCase().endsWith('.json') ? 'playwright' : 'junit'
        const os = deskStore.desks.find((d) => d.id === rep.desk_id)?.os || ''
        const parseRes = await fetch(deskStore.deskHttpUrl('local', '/api/fleet/report/parse'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ format, raw, os }),
        })
        const data = await parseRes.json()
        if (data?.ok && data.summary) {
          merged.passed += data.summary.passed || 0
          merged.failed += data.summary.failed || 0
          merged.flaky += data.summary.flaky || 0
          merged.skipped += data.summary.skipped || 0
          merged.total += data.summary.total || 0
          if (Array.isArray(data.summary.failures)) {
            merged.failures.push(...data.summary.failures)
          }
        }
      } catch {}
    }
    if (merged.total > 0) {
      reportsByRun.value[run.id] = merged
    }
  }

  async function scheduleNightlyCron(command: string, cwd: string, preset: string): Promise<boolean> {
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/cron'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: `Fleet Nightly (${preset})`,
          schedule: '0 2 * * *',
          command,
          cwd: cwd || '.',
          enabled: true,
        }),
      })
      const data = await res.json()
      return Boolean(res.ok && data?.ok)
    } catch {
      return false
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

  async function aggregateRunMetrics(run: FleetRunRecord): Promise<AggregateMetricsSummary | null> {
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/fleet/metrics/aggregate'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          samples: run.targets.map((t) => ({
            desk_id: t.desk_id,
            output_tail: t.output_tail,
            duration_ms: t.duration_ms,
          })),
        }),
      })
      const data = await res.json()
      if (data?.ok && data.summary) {
        metricsByRun.value[run.id] = data.summary
        return data.summary
      }
    } catch {}
    return null
  }

  async function pruneRetention(maxRuns = 50, maxAgeDays = 7) {
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/fleet/retention/prune'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ max_runs: maxRuns, max_age_days: maxAgeDays }),
      })
      const data = await res.json()
      if (data?.ok) {
        await loadRuns()
      }
      return data
    } catch {
      return null
    }
  }

  return {
    runs,
    probes,
    artifactsByRun,
    metricsByRun,
    reportsByRun,
    loadingRuns,
    probing,
    running,
    collectingArtifacts,
    error,
    loadRuns,
    probeDesks,
    launchFleetRun,
    retryFailedTargets,
    collectArtifacts,
    aggregateRunMetrics,
    pruneRetention,
    scheduleNightlyCron,
    abortRun,
  }
})
