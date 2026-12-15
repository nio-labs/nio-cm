import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { useDeskStore } from './deskStore'
import { useGridStore } from './gridStore'
import { useQueueStore } from './queueStore'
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
  const ws = useWebSocket()

  const readinessByDesk = ref<Record<string, AgentReadiness[]>>({})
  const probing = ref(false)
  const launching = ref(false)
  const runs = ref<AssembleRun[]>([])
  const activeRun = ref<AssembleRun | null>(null)
  const stagePaneIds = ref<Record<string, string>>({})
  const activeStageRole = ref<AssembleRole | null>(null)
  const errorMsg = ref('')
  const statusMsg = ref('')

  let stageStartedAt = 0
  let advancing = false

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
        if (!activeRun.value && runs.value.length > 0) {
          activeRun.value = runs.value[0]
        }
      }
    } catch {}
  }

  async function updateStageRemote(
    runId: string,
    role: AssembleRole,
    status: string,
    handoffId?: string
  ): Promise<AssembleRun | null> {
    try {
      const res = await fetch(
        deskStore.deskHttpUrl('local', `/api/assemble/runs/${encodeURIComponent(runId)}/stage`),
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ role, status, handoff_id: handoffId }),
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
    const effectiveCwd =
      role === 'developing' && run.worktree_path ? run.worktree_path : run.cwd

    // Reuse an existing idle/done matching pane on that Desk, or spawn a new agent pane
    let pane = gridStore.activePanes.find(
      (p) =>
        (p.deskId || 'local') === deskId &&
        p.shell === agentCmd &&
        queueStore.paneStatuses[p.id] !== 'running'
    )
    let isNewPane = false
    if (!pane) {
      const created = gridStore.addAgentPane(`${role}: ${agentCmd}`, effectiveCwd, deskId)
      if (!created) {
        errorMsg.value = `Cannot spawn ${role} pane: maximum pane limit reached.`
        await updateStageRemote(run.id, role, 'failed')
        return
      }
      const cliArgs = buildAgentCliArgs(nextStage.config.model, nextStage.config.extra_flags)
      gridStore.switchPaneAgent(created.id, agentCmd, cliArgs)
      pane = created
      isNewPane = true
    }

    stagePaneIds.value = { ...stagePaneIds.value, [role]: pane.id }
    activeStageRole.value = role
    stageStartedAt = Date.now()
    queueStore.setPaneStatus(pane.id, 'running')

    await updateStageRemote(run.id, role, 'running')
    statusMsg.value = `Running ${role} (${agentCmd} @ ${deskStore.deskLabel(deskId)})...`

    const sendPrompt = async () => {
      if (!pane?.sessionId) return
      await ws
        .sendCommand(
          'pty_write',
          { sessionId: pane.sessionId, data: `${nextStage.prompt}\r` },
          deskId
        )
        .catch(() => {})
    }

    if (isNewPane) {
      setTimeout(() => {
        void sendPrompt()
      }, 1500)
    } else {
      await sendPrompt()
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
      const updated = await updateStageRemote(
        activeRun.value.id,
        activeStageRole.value,
        'completed'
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
        statusMsg.value = `Aborted ${data.run.id}.`
        await loadRuns()
      }
    } catch {}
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
    if (Date.now() - stageStartedAt < 2500) return
    if (st === 'done' || st === 'idle') {
      void completeActiveStageAndAdvance()
    } else if (st === 'error') {
      const failedRole = activeStageRole.value
      activeStageRole.value = null
      errorMsg.value = `Stage ${failedRole} exited with an error.`
      void updateStageRemote(activeRun.value.id, failedRole, 'failed')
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
    probeDesks,
    loadRuns,
    launchRun,
    completeActiveStageAndAdvance,
    abortActiveRun,
    jumpToStagePane,
  }
})
