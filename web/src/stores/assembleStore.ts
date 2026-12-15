import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { useDeskStore } from './deskStore'
import { useGridStore } from './gridStore'
import { useQueueStore } from './queueStore'
import { useCheckpointStore } from './checkpointStore'
import { useWebSocket } from '../composables/useWebSocket'

export type AssembleRole = 'planning' | 'developing' | 'verifying' | 'auditing'

export interface AgentReadiness {
  id: string
  label: string
  command: string
  installed: boolean
  ready: boolean
  status: 'ready' | 'needs_auth' | 'not_installed'
  auth_hint: string
  install_hint: string
  login_command: string
}

export interface AssembleStageInput {
  role: AssembleRole
  enabled: boolean
  agent: string
  desk_id: string
  model: string
  extra_flags: string
  use_worktree: boolean
  use_gpu_hub: boolean
}

export interface AssembleStageState {
  config: AssembleStageInput
  status: string
  prompt: string
  env?: Record<string, string>
  handoff_id: string
  output: string
}

export interface AssembleRun {
  id: string
  goal: string
  cwd: string
  worktree_branch?: string
  worktree_path?: string
  status: string
  stages: AssembleStageState[]
  created_at_ms: number
}

export function stripAnsi(text: string): string {
  return text.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '').replace(/\r/g, '')
}

export function buildPromptWithHandoff(run: AssembleRun, stage: AssembleStageState): string {
  const idx = run.stages.findIndex((s) => s.config.role === stage.config.role)
  const prior = (idx > 0 ? run.stages.slice(0, idx) : []).filter(
    (s) => s.status === 'completed' && s.output && s.output.trim().length > 0
  )
  if (prior.length === 0) return stage.prompt
  const contextBlocks = prior.map((s) => {
    const tail = s.output.trim().slice(-1200)
    return `[${s.config.role} output]:\n${tail}`
  })
  return `${stage.prompt}\n\n[Previous Stage Context]\n${contextBlocks.join('\n\n')}`
}

export function normalizeRemoteCwd(cwd: string, deskId: string): string {
  const trimmed = cwd.trim() || '~'
  if (deskId === 'local' || trimmed.startsWith('~')) return trimmed
  const m = trimmed.match(/^\/(?:home|Users)\/[^/]+(?:\/(.*))?$/)
  if (m) {
    return m[1] ? `~/${m[1]}` : '~'
  }
  return trimmed
}

export function buildAgentCliArgs(model: string, extraFlags: string): string[] | undefined {
  const args: string[] = []
  const m = model.trim()
  if (m) {
    args.push('--model', m)
  }
  const extra = extraFlags.trim()
  if (extra) {
    for (const part of extra.split(/\s+/)) {
      if (part) args.push(part)
    }
  }
  return args.length > 0 ? args : undefined
}

export const useAssembleStore = defineStore('assemble', () => {
  const deskStore = useDeskStore()
  const gridStore = useGridStore()
  const queueStore = useQueueStore()
  const checkpointStore = useCheckpointStore()
  const ws = useWebSocket()

  const ASSEMBLE_UI_STATE_KEY = 'niocm_assemble_state'
  const autoCheckpoints = ref(false)
  const readinessByDesk = ref<Record<string, AgentReadiness[]>>({})
  const probing = ref(false)
  const launching = ref(false)
  const runs = ref<AssembleRun[]>([])
  const activeRun = ref<AssembleRun | null>(null)
  const stagePaneIds = ref<Record<string, string>>({})
  const activeStageRole = ref<AssembleRole | null>(null)
  const errorMsg = ref('')
  const statusMsg = ref('')

  function persistUiState() {
    try {
      localStorage.setItem(
        ASSEMBLE_UI_STATE_KEY,
        JSON.stringify({
          activeRunId: activeRun.value?.id || null,
          stagePaneIds: stagePaneIds.value,
          activeStageRole: activeStageRole.value,
        })
      )
    } catch {}
  }

  watch([() => activeRun.value?.id, stagePaneIds, activeStageRole], persistUiState, { deep: true })

  let stageStartedAt = 0
  let stageGeneration = 0
  let promptDelivered = false
  let advancing = false
  let activeStageSessionId = ''
  let activeStageOutput = ''
  let activeStageDeskId = 'local'
  let lastSyncedDeskId = 'local'
  let deskCwds: Record<string, string> = {}

  if (typeof (ws as { onEvent?: unknown }).onEvent === 'function') {
    ;(
      ws as { onEvent: (ev: string, cb: (p: { sessionId?: string; data?: string }) => void) => void }
    ).onEvent('pty_output', (payload) => {
      if (
        !activeStageRole.value ||
        !activeStageSessionId ||
        payload?.sessionId !== activeStageSessionId ||
        typeof payload?.data !== 'string'
      ) {
        return
      }
      activeStageOutput = (activeStageOutput + stripAnsi(payload.data)).slice(-4000)
    })
  }

  async function probeDesks(deskIds: string[]) {
    probing.value = true
    try {
      const unique = Array.from(new Set(deskIds))
      for (const dId of unique) {
        try {
          const res = await fetch(deskStore.deskHttpUrl(dId, '/api/agents/status'))
          const data = await res.json()
          if (data?.ok && Array.isArray(data.agents)) {
            readinessByDesk.value[dId] = data.agents
          }
        } catch {}
      }
    } finally {
      probing.value = false
    }
  }

  async function loadRuns() {
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/assemble/runs'))
      const data = await res.json()
      if (data?.ok && Array.isArray(data.runs)) {
        runs.value = data.runs
        let saved: {
          activeRunId?: string | null
          stagePaneIds?: Record<string, string>
          activeStageRole?: AssembleRole | null
        } | null = null
        try {
          const raw = localStorage.getItem(ASSEMBLE_UI_STATE_KEY)
          if (raw) saved = JSON.parse(raw)
        } catch {}
        if (!activeRun.value && runs.value.length > 0) {
          const matched = saved?.activeRunId
            ? runs.value.find((r) => r.id === saved?.activeRunId)
            : undefined
          activeRun.value = matched || runs.value[0]
          if (matched && saved?.stagePaneIds && Object.keys(stagePaneIds.value).length === 0) {
            stagePaneIds.value = saved.stagePaneIds
          }
          if (matched && matched.status === 'running' && saved?.activeStageRole) {
            activeStageRole.value = saved.activeStageRole
          }
        }
      }
    } catch {}
  }

  async function updateStageRemote(
    runId: string,
    role: AssembleRole,
    status: string,
    handoffId?: string,
    output?: string
  ): Promise<AssembleRun | null> {
    try {
      const res = await fetch(
        deskStore.deskHttpUrl('local', `/api/assemble/runs/${encodeURIComponent(runId)}/stage`),
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ role, status, handoff_id: handoffId, output }),
        }
      )
      const data = await res.json()
      if (data?.ok && data.run) {
        activeRun.value = data.run
        const idx = runs.value.findIndex((r) => r.id === data.run.id)
        if (idx >= 0) runs.value[idx] = data.run
        return data.run as AssembleRun
      }
    } catch {}
    return null
  }

  async function syncWorktreeAcrossDesks(
    srcDeskId: string,
    srcCwd: string,
    dstDeskId: string,
    dstBaseCwd: string,
    worktreeBranch?: string
  ): Promise<{ ok: true; targetCwd: string } | { ok: false; error: string }> {
    try {
      const expRes = await fetch(
        deskStore.deskHttpUrl(
          srcDeskId,
          `/api/git/patch-export?cwd=${encodeURIComponent(srcCwd)}`
        )
      )
      const expData = await expRes.json()
      if (!expData?.ok) {
        return { ok: false, error: expData?.error || `Failed to export patch from ${srcDeskId}` }
      }
      const needsWorktreeInit = Boolean(worktreeBranch && !deskCwds[dstDeskId])
      if (!expData.has_changes && !needsWorktreeInit) {
        return { ok: true, targetCwd: dstBaseCwd }
      }
      const applyRes = await fetch(deskStore.deskHttpUrl(dstDeskId, '/api/git/patch-apply'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          cwd: dstBaseCwd,
          branch: worktreeBranch || undefined,
          create_worktree: needsWorktreeInit,
          reset_clean: Boolean(deskCwds[dstDeskId] || needsWorktreeInit),
          patch: expData.patch || '',
          untracked: expData.untracked || [],
        }),
      })
      const applyData = await applyRes.json()
      if (!applyData?.ok) {
        return { ok: false, error: applyData?.error || `Failed to apply patch on ${dstDeskId}` }
      }
      return { ok: true, targetCwd: applyData.target_cwd || dstBaseCwd }
    } catch (e: unknown) {
      return { ok: false, error: e instanceof Error ? e.message : String(e) }
    }
  }

  async function startNextPendingStage(run: AssembleRun) {
    if (run.status !== 'running') {
      activeStageRole.value = null
      return
    }
    const nextStage = run.stages.find((s) => s.config.enabled && s.status === 'pending')
    if (!nextStage) {
      activeStageRole.value = null
      statusMsg.value = `Nio Assemble run ${run.id} completed all stages.`
      return
    }

    const role = nextStage.config.role
    const deskId = nextStage.config.desk_id || 'local'
    const agentCmd = nextStage.config.agent || 'nio'
    let effectiveCwd =
      deskCwds[deskId] ||
      (deskId === 'local'
        ? run.worktree_path || run.cwd
        : normalizeRemoteCwd(run.cwd, deskId))
    if (deskId !== lastSyncedDeskId) {
      const srcDesk = lastSyncedDeskId
      const srcCwd = deskCwds[srcDesk] || run.worktree_path || run.cwd
      statusMsg.value = `Syncing worktree from ${deskStore.deskLabel(srcDesk)} → ${deskStore.deskLabel(deskId)}...`
      const synced = await syncWorktreeAcrossDesks(
        srcDesk,
        srcCwd,
        deskId,
        effectiveCwd,
        run.worktree_branch
      )
      if (!synced.ok) {
        errorMsg.value = `Cross-desk sync failed (${srcDesk} → ${deskId}): ${synced.error}`
        await updateStageRemote(run.id, role, 'failed')
        return
      }
      effectiveCwd = synced.targetCwd
      deskCwds[deskId] = effectiveCwd
    } else {
      deskCwds[deskId] = effectiveCwd
    }
    const stageEnv = nextStage.env && Object.keys(nextStage.env).length > 0 ? nextStage.env : undefined
    if (autoCheckpoints.value) {
      await checkpointStore.createCheckpoint(effectiveCwd, `Assemble: before ${role}`, deskId)
    }

    // Reuse an existing idle/done matching pane on that Desk only when cwd and env match,
    // otherwise spawn a new agent pane in the target worktree/env.
    let pane = !stageEnv
      ? gridStore.activePanes.find(
          (p) =>
            (p.deskId || 'local') === deskId &&
            p.shell === agentCmd &&
            (p.cwd || '~') === effectiveCwd &&
            queueStore.paneStatuses[p.id] !== 'running'
        )
      : undefined
    let isNewPane = false
    if (!pane) {
      const created = gridStore.addAgentPane(`${role}: ${agentCmd}`, effectiveCwd, deskId)
      if (!created) {
        errorMsg.value = `Cannot spawn ${role} pane: maximum pane limit reached.`
        await updateStageRemote(run.id, role, 'failed')
        return
      }
      const cliArgs = buildAgentCliArgs(nextStage.config.model, nextStage.config.extra_flags)
      gridStore.switchPaneAgent(created.id, agentCmd, cliArgs, stageEnv)
      pane = created
      isNewPane = true
    }

    stagePaneIds.value = { ...stagePaneIds.value, [role]: pane.id }
    activeStageRole.value = role
    activeStageDeskId = deskId
    activeStageSessionId = pane.sessionId
    activeStageOutput = ''
    stageStartedAt = Date.now()
    promptDelivered = false
    const currentGen = ++stageGeneration
    queueStore.setPaneStatus(pane.id, 'running')

    await updateStageRemote(run.id, role, 'running')
    statusMsg.value = `Running ${role} (${agentCmd} @ ${deskStore.deskLabel(deskId)})...`

    const fullPrompt = buildPromptWithHandoff(run, nextStage)
    const deliverPrompt = async (attemptsLeft: number, delayMs: number): Promise<void> => {
      if (currentGen !== stageGeneration || !pane?.sessionId) return
      if (delayMs > 0) {
        await new Promise((r) => setTimeout(r, delayMs))
      }
      if (currentGen !== stageGeneration || !pane?.sessionId) return
      try {
        await ws.sendCommand(
          'pty_write',
          { sessionId: pane.sessionId, data: `${fullPrompt}\r` },
          deskId
        )
        if (currentGen === stageGeneration) {
          promptDelivered = true
        }
      } catch {
        if (attemptsLeft > 1 && currentGen === stageGeneration) {
          void deliverPrompt(attemptsLeft - 1, 400)
        } else if (currentGen === stageGeneration) {
          errorMsg.value = `Failed to deliver prompt to ${role} pane.`
        }
      }
    }

    if (isNewPane) {
      void deliverPrompt(12, 400)
    } else {
      await deliverPrompt(3, 0)
    }
  }

  async function launchRun(input: {
    goal: string
    cwd: string
    stages: AssembleStageInput[]
  }) {
    errorMsg.value = ''
    statusMsg.value = ''
    if (!input.goal.trim()) {
      errorMsg.value = 'Enter a goal for Nio Assemble.'
      return
    }

    launching.value = true
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/assemble/runs'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          goal: input.goal.trim(),
          cwd: input.cwd.trim() || '~',
          stages: input.stages,
        }),
      })
      const data = await res.json()
      if (!data?.ok || !data.run) {
        errorMsg.value = data?.error || 'Failed to launch Nio Assemble run.'
        return
      }
      const created: AssembleRun = data.run
      stagePaneIds.value = {}
      deskCwds = { local: created.worktree_path || created.cwd }
      lastSyncedDeskId = created.stages.find((s) => s.config.enabled)?.config.desk_id || 'local'
      activeRun.value = created
      runs.value.unshift(created)
      await startNextPendingStage(created)
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      launching.value = false
    }
  }

  async function completeActiveStageAndAdvance() {
    if (advancing || !activeRun.value || !activeStageRole.value) return
    advancing = true
    try {
      const capturedOutput = activeStageOutput.trim() || undefined
      activeStageOutput = ''
      activeStageSessionId = ''
      lastSyncedDeskId = activeStageDeskId
      const updated = await updateStageRemote(
        activeRun.value.id,
        activeStageRole.value,
        'completed',
        undefined,
        capturedOutput
      )
      if (updated) {
        await startNextPendingStage(updated)
      }
    } finally {
      advancing = false
    }
  }

  async function abortActiveRun() {
    if (!activeRun.value) return
    try {
      const res = await fetch(
        deskStore.deskHttpUrl(
          'local',
          `/api/assemble/runs/${encodeURIComponent(activeRun.value.id)}/abort`
        ),
        { method: 'POST' }
      )
      const data = await res.json()
      if (data?.ok && data.run) {
        activeRun.value = data.run
        activeStageRole.value = null
        activeStageSessionId = ''
        activeStageOutput = ''
        promptDelivered = false
        stageGeneration++
        statusMsg.value = `Aborted ${data.run.id}.`
        await loadRuns()
      }
    } catch {}
  }

  async function retryStage(role: AssembleRole) {
    if (!activeRun.value || advancing) return
    errorMsg.value = ''
    const updated = await updateStageRemote(activeRun.value.id, role, 'pending')
    if (updated) {
      await startNextPendingStage(updated)
    }
  }

  async function cleanupRunWorktree(run: AssembleRun) {
    if (!run.worktree_path) return
    errorMsg.value = ''
    try {
      const url = deskStore.deskHttpUrl(
        'local',
        `/api/worktrees?cwd=${encodeURIComponent(run.cwd)}&path=${encodeURIComponent(run.worktree_path)}`
      )
      const res = await fetch(url, { method: 'DELETE' })
      const data = await res.json()
      if (!data?.ok) {
        errorMsg.value = data?.error || 'Failed to remove worktree.'
        return
      }
      run.worktree_path = ''
      run.worktree_branch = ''
      statusMsg.value = 'Cleaned up Assemble worktree.'
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    }
  }

  function jumpToStagePane(role: AssembleRole) {
    const paneId = stagePaneIds.value[role]
    if (paneId) {
      gridStore.setFocused(paneId)
    }
  }

  const activeStagePaneStatus = computed(() => {
    if (!activeStageRole.value) return undefined
    const paneId = stagePaneIds.value[activeStageRole.value]
    return paneId ? queueStore.paneStatuses[paneId] : undefined
  })

  watch(activeStagePaneStatus, (st) => {
    if (!activeRun.value || activeRun.value.status !== 'running' || !activeStageRole.value) {
      return
    }
    if (st === 'error') {
      const failedRole = activeStageRole.value
      activeStageRole.value = null
      promptDelivered = false
      errorMsg.value = `Stage ${failedRole} exited with an error.`
      void updateStageRemote(activeRun.value.id, failedRole, 'failed')
      return
    }
    if (!promptDelivered || Date.now() - stageStartedAt < 1500) return
    if (st === 'done' || st === 'idle') {
      void completeActiveStageAndAdvance()
    }
  })

  return {
    readinessByDesk,
    probing,
    launching,
    runs,
    activeRun,
    stagePaneIds,
    activeStageRole,
    errorMsg,
    statusMsg,
    autoCheckpoints,
    probeDesks,
    loadRuns,
    launchRun,
    completeActiveStageAndAdvance,
    retryStage,
    cleanupRunWorktree,
    abortActiveRun,
    jumpToStagePane,
  }
})
