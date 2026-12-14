<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useGridStore } from '../../stores/gridStore'
import { useQueueStore } from '../../stores/queueStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Copy01Icon, RefreshIcon } from '@hugeicons/core-free-icons'

export interface HandoffDraft {
  paneId?: string
  fromAgent?: string
  cwd?: string
  context?: string
}

interface HandoffRecord {
  data_id: string
  from_agent: string
  to_agent: string
  cwd: string
  context: string
  created_at_ms: number
}

const props = defineProps<{
  initialDraft?: HandoffDraft | null
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const gridStore = useGridStore()
const queueStore = useQueueStore()
const settingsStore = useSettingsStore()
const ws = useWebSocket()

const fromAgent = ref(props.initialDraft?.fromAgent || 'shell')
const cwd = ref(props.initialDraft?.cwd || '~')
const context = ref(props.initialDraft?.context || '')
const note = ref('')

type DeliveryTarget = 'pane' | 'queue' | 'new_pane'
const deliveryMode = ref<DeliveryTarget>('pane')

const candidatePanes = computed(() =>
  gridStore.activePanes.filter((p) => p.id !== props.initialDraft?.paneId)
)
const targetPaneId = ref(candidatePanes.value[0]?.id ?? '')
const targetQueueAgent = ref<string>('any')
const targetNewAgent = ref<string>(settingsStore.availableAgents[0]?.command ?? 'nio')

const handoffs = ref<HandoffRecord[]>([])
const loadingHistory = ref(false)
const submitting = ref(false)
const statusMsg = ref('')
const errorMsg = ref('')
const copiedId = ref<string | null>(null)

async function refreshHandoffs() {
  if (!ws.isConnected('local').value) return
  loadingHistory.value = true
  try {
    const res = await ws.sendCommand<{ handoffs?: HandoffRecord[] }>(
      'list_handoffs',
      { limit: 15 },
      'local'
    )
    handoffs.value = Array.isArray(res?.handoffs) ? res.handoffs : []
  } catch {
  } finally {
    loadingHistory.value = false
  }
}

onMounted(() => {
  if (!targetPaneId.value && candidatePanes.value.length > 0) {
    targetPaneId.value = candidatePanes.value[0].id
  } else if (candidatePanes.value.length === 0) {
    deliveryMode.value = 'queue'
  }
  void refreshHandoffs()
})

function buildHandoffPrompt(dataId: string, toLabel: string, toCmd: string): string {
  const cleanCwd = (cwd.value || '~').replace(/\/$/, '')
  const extra = note.value.trim() ? ` Instruction: ${note.value.trim()}` : ''
  if (toCmd === 'nio') {
    return `Continue task [handoff data_id=${dataId}] from ${fromAgent.value} in ${cwd.value}.${extra} Call mcp__niocm__get_handoff(data_id="${dataId}") to load prior context.`
  }
  return `Continue task [handoff data_id=${dataId}] from ${fromAgent.value} to ${toLabel} in ${cwd.value}.${extra} Read ${cleanCwd}/.nio/handoffs/${dataId}.json directly to load prior context.`
}

async function dispatchHandoff() {
  errorMsg.value = ''
  statusMsg.value = ''
  if (!context.value.trim()) {
    errorMsg.value = 'Provide session context to hand off.'
    return
  }

  let toCmd = 'any'
  let toLabel = 'Next Available Agent'
  if (deliveryMode.value === 'pane') {
    const pane = candidatePanes.value.find((p) => p.id === targetPaneId.value)
    if (!pane) {
      errorMsg.value = 'Select a target open pane.'
      return
    }
    toCmd = pane.shell
    toLabel = settingsStore.agentLabelForCommand(pane.shell)
  } else if (deliveryMode.value === 'queue') {
    toCmd = targetQueueAgent.value
    toLabel =
      toCmd === 'any' ? 'Any Idle Agent' : settingsStore.agentLabelForCommand(toCmd)
  } else {
    toCmd = targetNewAgent.value
    toLabel = settingsStore.agentLabelForCommand(toCmd)
  }

  submitting.value = true
  try {
    const saved = await ws.sendCommand<{ data_id?: string }>(
      'save_handoff',
      {
        fromAgent: fromAgent.value,
        toAgent: toLabel,
        cwd: cwd.value || '~',
        context: context.value.trim(),
      },
      'local'
    )
    const dataId = saved?.data_id || `hd_${Date.now()}`
    const prompt = buildHandoffPrompt(dataId, toLabel, toCmd)

    if (deliveryMode.value === 'pane') {
      const pane = candidatePanes.value.find((p) => p.id === targetPaneId.value)!
      if (!pane.sessionId) {
        errorMsg.value = 'Target pane has no active PTY session.'
        return
      }
      await ws.sendCommand(
        'pty_write',
        { sessionId: pane.sessionId, data: `${prompt}\r` },
        pane.deskId || 'local'
      )
      gridStore.setFocused(pane.id)
      statusMsg.value = `Sent handoff ${dataId} to #${pane.sequenceId || ''} ${pane.title}.`
    } else if (deliveryMode.value === 'queue') {
      queueStore.enqueue(prompt, toCmd)
      statusMsg.value = `Queued handoff ${dataId} for ${toLabel}.`
    } else {
      const bridgeArgs =
        toCmd === 'nio'
          ? undefined
          : ['bridge', 'run', '--interactive', '--agent', toCmd, '--goal', prompt]
      const created = gridStore.addAgentPane(toLabel, cwd.value || undefined)
      if (!created) {
        errorMsg.value = 'Maximum pane limit reached.'
        return
      }
      gridStore.switchPaneAgent(created.id, toCmd, bridgeArgs)
      if (toCmd === 'nio') {
        setTimeout(() => {
          if (created.sessionId) {
            ws.sendCommand(
              'pty_write',
              { sessionId: created.sessionId, data: `${prompt}\r` },
              created.deskId || 'local'
            ).catch(() => {})
          }
        }, 1500)
      }
      statusMsg.value = `Opened new ${toLabel} pane with handoff ${dataId}.`
    }

    await refreshHandoffs()
  } catch (e: unknown) {
    errorMsg.value = e instanceof Error ? e.message : String(e)
  } finally {
    submitting.value = false
  }
}

function loadRecordIntoComposer(rec: HandoffRecord) {
  fromAgent.value = rec.from_agent
  cwd.value = rec.cwd
  context.value = rec.context
  statusMsg.value = `Loaded ${rec.data_id} into composer.`
}

async function copyHandoffPrompt(rec: HandoffRecord) {
  const prompt = `Continue task [handoff data_id=${rec.data_id}] from ${rec.from_agent} in ${rec.cwd}. Read ${(rec.cwd || '~').replace(/\/$/, '')}/.nio/handoffs/${rec.data_id}.json or call mcp__niocm__get_handoff(data_id="${rec.data_id}").`
  try {
    await navigator.clipboard.writeText(prompt)
    copiedId.value = rec.data_id
    setTimeout(() => {
      if (copiedId.value === rec.data_id) copiedId.value = null
    }, 1500)
  } catch {}
}
</script>

<template>
  <AppModal
    title="Agent Session Handoff"
    description="Transfer structured terminal context to another open pane, the Auto-Dispatch Queue, or a new agent pane."
    max-width-class="max-w-2xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Composer -->
      <div class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-2.5">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>From Agent / Source</span>
            <input
              v-model="fromAgent"
              type="text"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            />
          </label>
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>Workspace CWD</span>
            <input
              v-model="cwd"
              type="text"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs font-mono text-foreground"
            />
          </label>
        </div>

        <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
          <span>Session Context</span>
          <textarea
            v-model="context"
            rows="3"
            placeholder="Paste or edit the key findings, errors, or next steps to hand off..."
            class="w-full rounded-md border border-border bg-background p-2 text-xs font-mono text-foreground resize-y"
          />
        </label>

        <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
          <span>Optional Handoff Instruction</span>
          <input
            v-model="note"
            type="text"
            placeholder="e.g. Fix the failing clippy warning and rerun tests"
            class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
          />
        </label>

        <!-- Delivery Target -->
        <div class="flex flex-wrap items-end gap-2 pt-1">
          <div class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>Deliver To</span>
            <div class="inline-flex rounded-md border border-border bg-background p-0.5">
              <button
                type="button"
                @click="deliveryMode = 'pane'"
                :disabled="candidatePanes.length === 0"
                class="px-2 py-1 rounded text-[11px] font-medium transition-colors disabled:opacity-40"
                :class="deliveryMode === 'pane' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              >
                Open Pane
              </button>
              <button
                type="button"
                @click="deliveryMode = 'queue'"
                class="px-2 py-1 rounded text-[11px] font-medium transition-colors"
                :class="deliveryMode === 'queue' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              >
                Queue
              </button>
              <button
                type="button"
                @click="deliveryMode = 'new_pane'"
                class="px-2 py-1 rounded text-[11px] font-medium transition-colors"
                :class="deliveryMode === 'new_pane' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
              >
                New Pane
              </button>
            </div>
          </div>

          <label v-if="deliveryMode === 'pane'" class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[160px]">
            <span>Target Pane</span>
            <select
              v-model="targetPaneId"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            >
              <option v-for="p in candidatePanes" :key="p.id" :value="p.id">
                #{{ p.sequenceId || '?' }} {{ p.title }} ({{ p.shell }})
              </option>
            </select>
          </label>

          <label v-else-if="deliveryMode === 'queue'" class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[160px]">
            <span>Queue Target Agent</span>
            <select
              v-model="targetQueueAgent"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            >
              <option value="any">Any Idle Agent</option>
              <option v-for="ag in settingsStore.availableAgents" :key="ag.command" :value="ag.command">
                {{ ag.label }}
              </option>
            </select>
          </label>

          <label v-else class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[160px]">
            <span>New Pane Agent</span>
            <select
              v-model="targetNewAgent"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            >
              <option v-for="ag in settingsStore.availableAgents" :key="ag.command" :value="ag.command">
                {{ ag.label }}
              </option>
            </select>
          </label>

          <Button size="sm" :disabled="submitting" @click="dispatchHandoff" class="h-8">
            {{ submitting ? 'Sending...' : 'Send Handoff' }}
          </Button>
        </div>

        <p v-if="errorMsg" class="text-[11px] text-destructive">{{ errorMsg }}</p>
        <p v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</p>
      </div>

      <!-- Recent Handoffs -->
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <span class="text-xs font-semibold text-foreground">Recent Handoffs</span>
          <Badge variant="outline" class="text-[10px] tabular-nums">{{ handoffs.length }}</Badge>
        </div>
        <Button
          variant="ghost"
          size="sm"
          @click="refreshHandoffs"
          :disabled="loadingHistory"
          class="h-7 px-2 text-[11px]"
        >
          <HugeiconsIcon :icon="RefreshIcon" class="w-3.5 h-3.5 mr-1" />
          Refresh
        </Button>
      </div>

      <div v-if="handoffs.length === 0" class="rounded-lg border border-dashed border-border py-6 px-4 text-center">
        <p class="text-xs font-medium text-foreground">No saved handoffs yet</p>
        <p class="text-[11px] text-muted-foreground mt-1">
          Use "Handoff Context..." from any pane or send one above to persist MCP &amp; workspace handoff records.
        </p>
      </div>

      <div v-else class="flex flex-col gap-2 max-h-60 overflow-y-auto pr-0.5">
        <div
          v-for="rec in handoffs"
          :key="rec.data_id"
          class="rounded-lg border border-border bg-card px-3 py-2 flex flex-col gap-1"
        >
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-1.5 min-w-0">
              <Badge variant="outline" class="text-[10px] font-mono">{{ rec.data_id }}</Badge>
              <span class="text-xs font-medium text-foreground truncate">
                {{ rec.from_agent }} → {{ rec.to_agent }}
              </span>
            </div>
            <div class="flex items-center gap-1 shrink-0">
              <Button
                variant="outline"
                size="sm"
                @click="copyHandoffPrompt(rec)"
                class="h-6 px-2 text-[10px]"
              >
                <HugeiconsIcon :icon="Copy01Icon" class="w-3 h-3 mr-1" />
                {{ copiedId === rec.data_id ? 'Copied' : 'Prompt' }}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                @click="loadRecordIntoComposer(rec)"
                class="h-6 px-2 text-[10px]"
              >
                Load
              </Button>
            </div>
          </div>
          <p class="text-[11px] font-mono text-muted-foreground line-clamp-2">
            {{ rec.context }}
          </p>
        </div>
      </div>
    </div>
  </AppModal>
</template>
