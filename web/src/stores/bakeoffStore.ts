import { ref } from 'vue'
import { defineStore } from 'pinia'
import { useDeskStore } from './deskStore'
import { useGridStore } from './gridStore'
import { useQueueStore } from './queueStore'
import { buildAgentCliArgs } from './assembleStore'
import { useWebSocket } from '../composables/useWebSocket'

export interface BakeoffContenderInput {
  id: string
  agent: string
  desk_id: string
  model: string
  extra_flags: string
  use_gpu_hub: boolean
}

export interface BakeoffContenderState {
  config: BakeoffContenderInput
  branch: string
  worktree_path: string
  status: string
  prompt: string
  env?: Record<string, string>
  files_changed: number
  additions: number
  deletions: number
  changed_files: string[]
  diff_preview: string
}

export interface BakeoffRun {
  id: string
  prompt: string
  cwd: string
  status: string
  winner_id: string
  contenders: BakeoffContenderState[]
  created_at_ms: number
}

export const useBakeoffStore = defineStore('bakeoff', () => {
  const deskStore = useDeskStore()
  const gridStore = useGridStore()
  const queueStore = useQueueStore()
  const ws = useWebSocket()

  const runs = ref<BakeoffRun[]>([])
  const activeRun = ref<BakeoffRun | null>(null)
  const contenderPaneIds = ref<Record<string, string>>({})
  const launching = ref(false)
  const comparing = ref(false)
  const picking = ref(false)
  const errorMsg = ref('')
  const statusMsg = ref('')

  async function loadRuns() {
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/bakeoff/runs'))
      const data = await res.json()
      if (data?.ok && Array.isArray(data.runs)) {
        runs.value = data.runs
        if (!activeRun.value && runs.value.length > 0) {
          activeRun.value = runs.value[0]
        }
      }
    } catch {}
  }

  function deliverPromptWithRetry(
    sessionId: string,
    prompt: string,
    deskId: string,
    attemptsLeft = 12,
    delayMs = 400
  ) {
    setTimeout(async () => {
      try {
        await ws.sendCommand('pty_write', { sessionId, data: `${prompt}\r` }, deskId)
      } catch {
        if (attemptsLeft > 1) {
          deliverPromptWithRetry(sessionId, prompt, deskId, attemptsLeft - 1, 400)
        }
      }
    }, delayMs)
  }

  async function launchBakeoff(input: {
    prompt: string
    cwd: string
    contenders: BakeoffContenderInput[]
  }) {
    errorMsg.value = ''
    statusMsg.value = ''
    if (!input.prompt.trim()) {
      errorMsg.value = 'Enter a prompt for the Bake-Off.'
      return
    }
    launching.value = true
    try {
      const res = await fetch(deskStore.deskHttpUrl('local', '/api/bakeoff/runs'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          prompt: input.prompt.trim(),
          cwd: input.cwd.trim() || '~',
          contenders: input.contenders,
        }),
      })
      const data = await res.json()
      if (!data?.ok || !data.run) {
        errorMsg.value = data?.error || 'Failed to start Bake-Off.'
        return
      }
      const created: BakeoffRun = data.run
      activeRun.value = created
      runs.value.unshift(created)

      const paneMap: Record<string, string> = {}
      for (const c of created.contenders) {
        const deskId = c.config.desk_id || 'local'
        const agentCmd = c.config.agent || 'claude'
        const pane = gridStore.addAgentPane(
          `Bake-Off ${c.config.id}: ${agentCmd}`,
          c.worktree_path,
          deskId
        )
        if (!pane) {
          errorMsg.value = `Cannot spawn contender ${c.config.id}: maximum pane limit reached.`
          continue
        }
        const cliArgs = buildAgentCliArgs(c.config.model, c.config.extra_flags)
        const stageEnv = c.env && Object.keys(c.env).length > 0 ? c.env : undefined
        gridStore.switchPaneAgent(pane.id, agentCmd, cliArgs, stageEnv)
        queueStore.setPaneStatus(pane.id, 'running')
        paneMap[c.config.id] = pane.id
        deliverPromptWithRetry(pane.sessionId, c.prompt, deskId)
      }
      contenderPaneIds.value = paneMap
      statusMsg.value = `Started Bake-Off ${created.id} with ${created.contenders.length} contenders.`
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      launching.value = false
    }
  }

  async function compareRun(runId: string) {
    comparing.value = true
    errorMsg.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl('local', `/api/bakeoff/runs/${encodeURIComponent(runId)}/compare`)
      )
      const data = await res.json()
      if (data?.ok && data.run) {
        activeRun.value = data.run
        const idx = runs.value.findIndex((r) => r.id === data.run.id)
        if (idx >= 0) runs.value[idx] = data.run
      } else {
        errorMsg.value = data?.error || 'Failed to compare contenders.'
      }
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      comparing.value = false
    }
  }

  async function pickWinner(runId: string, winnerId: string) {
    picking.value = true
    errorMsg.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl('local', `/api/bakeoff/runs/${encodeURIComponent(runId)}/pick`),
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ winner_id: winnerId }),
        }
      )
      const data = await res.json()
      if (data?.ok && data.run) {
        activeRun.value = data.run
        const idx = runs.value.findIndex((r) => r.id === data.run.id)
        if (idx >= 0) runs.value[idx] = data.run
        statusMsg.value = `Applied Contender ${winnerId} to workspace and cleaned up temporary worktrees.`
      } else {
        errorMsg.value = data?.error || 'Failed to apply winner.'
      }
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      picking.value = false
    }
  }

  async function discardRun(runId: string) {
    errorMsg.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl('local', `/api/bakeoff/runs/${encodeURIComponent(runId)}/discard`),
        { method: 'POST' }
      )
      const data = await res.json()
      if (data?.ok && data.run) {
        activeRun.value = data.run
        const idx = runs.value.findIndex((r) => r.id === data.run.id)
        if (idx >= 0) runs.value[idx] = data.run
        statusMsg.value = `Discarded Bake-Off ${runId} and removed temporary worktrees.`
      }
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    }
  }

  function jumpToContenderPane(contenderId: string) {
    const paneId = contenderPaneIds.value[contenderId]
    if (paneId) gridStore.setFocused(paneId)
  }

  return {
    runs,
    activeRun,
    contenderPaneIds,
    launching,
    comparing,
    picking,
    errorMsg,
    statusMsg,
    loadRuns,
    launchBakeoff,
    compareRun,
    pickWinner,
    discardRun,
    jumpToContenderPane,
  }
})
