import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import type { Desk, TerminalPane } from '../types'
import { useGridStore } from './gridStore'
import { useSettingsStore } from './settingsStore'
import { useDeskStore } from './deskStore'
import { useWebSocket } from '../composables/useWebSocket'

export type PaneRunStatus = 'idle' | 'running' | 'needs_input' | 'done' | 'error'

export interface QueuedPrompt {
  id: string
  text: string
  preferredAgent?: string
  status: 'queued' | 'dispatched' | 'done' | 'failed'
  targetPaneId?: string
  targetPaneLabel?: string
  targetDeskLabel?: string
  score?: number
  createdAt: number
  dispatchedAt?: number
}

export function scoreDeskForDispatch(desk: Desk, latencyMs: number | null): number {
  let score = 100
  if (desk.telemetry) {
    const cpuFree = Math.max(0, Math.min(100, 100 - desk.telemetry.cpu_percent))
    score += cpuFree * 0.5
    if (desk.telemetry.mem_total_mb > 0) {
      const memFreeRatio = Math.max(
        0,
        Math.min(1, (desk.telemetry.mem_total_mb - desk.telemetry.mem_used_mb) / desk.telemetry.mem_total_mb)
      )
      score += memFreeRatio * 30
    }
  }
  if (latencyMs !== null && Number.isFinite(latencyMs)) {
    score -= Math.min(40, latencyMs / 10)
  }
  return Math.round(score * 10) / 10
}

export function pickBestAvailablePane(
  panes: TerminalPane[],
  paneStatuses: Record<string, PaneRunStatus>,
  isAgentFn: (cmd: string) => boolean,
  getDeskFn: (deskId?: string) => Desk,
  getLatencyFn: (deskId?: string) => number | null,
  isConnectedFn: (deskId?: string) => boolean,
  preferredAgent?: string
): { pane: TerminalPane; desk: Desk; score: number } | null {
  const candidates = panes
    .filter((p) => {
      if (!p.sessionId || !isAgentFn(p.shell)) return false
      if (preferredAgent && p.shell !== preferredAgent) return false
      const deskId = p.deskId || 'local'
      if (!isConnectedFn(deskId)) return false
      const st = paneStatuses[p.id] ?? 'idle'
      return st === 'idle' || st === 'done'
    })
    .map((pane) => {
      const deskId = pane.deskId || 'local'
      const desk = getDeskFn(deskId)
      const score = scoreDeskForDispatch(desk, getLatencyFn(deskId))
      return { pane, desk, score }
    })
    .sort((a, b) => b.score - a.score)

  return candidates[0] ?? null
}

export const useQueueStore = defineStore('queue', () => {
  const gridStore = useGridStore()
  const settingsStore = useSettingsStore()
  const deskStore = useDeskStore()
  const ws = useWebSocket()

  const items = ref<QueuedPrompt[]>([])
  const paneStatuses = ref<Record<string, PaneRunStatus>>({})
  const autoDispatch = ref(true)
  let dispatching = false

  const queuedCount = computed(() => items.value.filter((i) => i.status === 'queued').length)

  function setPaneStatus(paneId: string, status: PaneRunStatus) {
    paneStatuses.value[paneId] = status
    if (status === 'error') {
      for (const item of items.value) {
        if (item.status === 'dispatched' && item.targetPaneId === paneId) {
          item.status = 'failed'
        }
      }
    } else if (status === 'done' || status === 'idle') {
      for (const item of items.value) {
        if (item.status === 'dispatched' && item.targetPaneId === paneId) {
          item.status = 'done'
        }
      }
      if (autoDispatch.value) {
        void dispatchNext()
      }
    }
  }

  function removePaneStatus(paneId: string) {
    delete paneStatuses.value[paneId]
  }

  function enqueue(text: string, preferredAgent?: string): QueuedPrompt | null {
    const trimmed = text.trim()
    if (!trimmed) return null
    const item: QueuedPrompt = {
      id: `q-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
      text: trimmed,
      preferredAgent: preferredAgent?.trim() || undefined,
      status: 'queued',
      createdAt: Date.now(),
    }
    items.value.push(item)
    if (autoDispatch.value) {
      void dispatchNext()
    }
    return item
  }

  function removeItem(id: string) {
    items.value = items.value.filter((i) => i.id !== id)
  }

  function clearCompleted() {
    items.value = items.value.filter((i) => i.status === 'queued' || i.status === 'dispatched')
  }

  async function dispatchNext() {
    if (dispatching) return
    dispatching = true
    try {
      while (autoDispatch.value) {
        const nextItem = items.value.find((i) => i.status === 'queued')
        if (!nextItem) break

        const picked = pickBestAvailablePane(
          gridStore.activePanes,
          paneStatuses.value,
          (cmd) => settingsStore.isAgentCommand(cmd),
          (deskId) => deskStore.getDesk(deskId),
          (deskId) => ws.latencyMs(deskId).value,
          (deskId) => ws.isConnected(deskId).value,
          nextItem.preferredAgent
        )
        if (!picked) break

        const { pane, desk, score } = picked
        // Mark pane running immediately so subsequent queued items pick other free panes
        paneStatuses.value[pane.id] = 'running'
        nextItem.status = 'dispatched'
        nextItem.targetPaneId = pane.id
        nextItem.targetPaneLabel = `#${pane.sequenceId || 1} ${pane.title}`
        nextItem.targetDeskLabel = desk.hostname || desk.name
        nextItem.score = score
        nextItem.dispatchedAt = Date.now()

        try {
          await ws.sendCommand(
            'pty_write',
            { sessionId: pane.sessionId, data: `${nextItem.text}\r` },
            pane.deskId || 'local'
          )
        } catch {
          nextItem.status = 'failed'
          paneStatuses.value[pane.id] = 'error'
        }
      }
    } finally {
      dispatching = false
    }
  }

  return {
    items,
    paneStatuses,
    autoDispatch,
    queuedCount,
    setPaneStatus,
    removePaneStatus,
    enqueue,
    removeItem,
    clearCompleted,
    dispatchNext,
  }
})
