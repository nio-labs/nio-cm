<script setup lang="ts">
import { computed, ref } from 'vue'
import { useQueueStore, scoreDeskForDispatch } from '../../stores/queueStore'
import { useGridStore } from '../../stores/gridStore'
import { useDeskStore } from '../../stores/deskStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Robot01Icon } from '@hugeicons/core-free-icons'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const queueStore = useQueueStore()
const gridStore = useGridStore()
const deskStore = useDeskStore()
const settingsStore = useSettingsStore()
const ws = useWebSocket()

const promptInput = ref('')
const preferredAgent = ref('')

const agentPanes = computed(() =>
  gridStore.activePanes
    .filter((p) => settingsStore.isAgentCommand(p.shell))
    .map((p) => {
      const deskId = p.deskId || 'local'
      const desk = deskStore.getDesk(deskId)
      const status = queueStore.paneStatuses[p.id] ?? 'idle'
      const score = scoreDeskForDispatch(desk, ws.latencyMs(deskId).value)
      return { pane: p, desk, status, score }
    })
    .sort((a, b) => b.score - a.score)
)

function addPrompt() {
  const lines = promptInput.value
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
  if (lines.length === 0) return
  for (const line of lines) {
    queueStore.enqueue(line, preferredAgent.value || undefined)
  }
  promptInput.value = ''
}
</script>

<template>
  <AppModal
    title="Auto-Dispatch Prompt Queue"
    description="Queue prompts and automatically route them to available agent panes prioritized by Desk CPU, RAM, and latency."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="Robot01Icon" class="w-4 h-4" />
    </template>

    <div class="space-y-4">
      <!-- Composer -->
      <div class="space-y-2">
        <textarea
          v-model="promptInput"
          rows="3"
          placeholder="Enter 1 prompt per line (e.g.&#10;Fix failing tests in server/&#10;Audit error handling in ws.rs)"
          class="w-full p-2.5 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
        ></textarea>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2 text-xs">
            <select
              v-model="preferredAgent"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs outline-none focus:border-primary"
            >
              <option value="">Any Agent (Best Resource)</option>
              <option value="nio">NioAI (nio)</option>
              <option value="agy">AGY</option>
              <option value="codex">Codex</option>
              <option value="claude">Claude Code</option>
              <option value="opencode">OpenCode</option>
              <option value="kilo">Kilo</option>
            </select>
            <label class="flex items-center gap-1.5 text-[11px] cursor-pointer">
              <input
                v-model="queueStore.autoDispatch"
                @change="queueStore.autoDispatch && queueStore.dispatchNext()"
                type="checkbox"
                class="accent-primary"
              />
              <span>Auto-dispatch</span>
            </label>
          </div>
          <div class="flex items-center gap-1.5">
            <Button
              v-if="queueStore.items.some((i) => i.status === 'done' || i.status === 'failed')"
              variant="ghost"
              size="sm"
              @click="queueStore.clearCompleted()"
            >
              Clear Done
            </Button>
            <Button variant="default" size="sm" :disabled="!promptInput.trim()" @click="addPrompt">
              Add to Queue
            </Button>
          </div>
        </div>
      </div>

      <!-- Available Agent Panes Ranked by Resource Score -->
      <div class="rounded-lg border border-border/60 bg-muted/30 p-2.5 space-y-1.5">
        <div class="text-[11px] font-medium text-muted-foreground">
          Agent Panes Ranked by Desk Resources ({{ agentPanes.length }})
        </div>
        <div v-if="agentPanes.length === 0" class="text-[11px] text-muted-foreground">
          No agent panes open in this workspace yet. Spawn an agent pane (NioAI, Codex, Claude, etc.) to auto-dispatch.
        </div>
        <div v-else class="flex flex-wrap gap-1.5">
          <div
            v-for="ap in agentPanes"
            :key="ap.pane.id"
            class="inline-flex items-center gap-1.5 rounded border border-border/70 bg-background px-2 py-1 text-[10px]"
          >
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="ap.status === 'idle' || ap.status === 'done' ? 'bg-emerald-500' : 'bg-amber-500 animate-pulse'"
            ></span>
            <span class="font-medium text-foreground">#{{ ap.pane.sequenceId || 1 }} {{ ap.pane.shell }}</span>
            <span class="text-muted-foreground">@ {{ ap.desk.hostname || ap.desk.name }}</span>
            <Badge variant="outline" class="text-[9px] font-mono px-1 py-0 h-4">{{ ap.score }}</Badge>
          </div>
        </div>
      </div>

      <!-- Queue List -->
      <div class="max-h-56 overflow-y-auto space-y-1.5 pr-0.5">
        <div v-if="queueStore.items.length === 0" class="text-xs text-muted-foreground py-4 text-center">
          Queue is empty. Add prompts above to auto-dispatch across idle agent panes.
        </div>
        <div
          v-for="item in queueStore.items"
          :key="item.id"
          class="rounded-md border border-border/70 bg-card p-2.5 flex items-start justify-between gap-2"
        >
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <Badge
                variant="outline"
                class="text-[9px] uppercase"
                :class="
                  item.status === 'done'
                    ? 'border-emerald-500/40 text-emerald-500'
                    : item.status === 'dispatched'
                      ? 'border-primary/40 text-primary'
                      : item.status === 'failed'
                        ? 'border-destructive/40 text-destructive'
                        : 'text-muted-foreground'
                "
              >
                {{ item.status }}
              </Badge>
              <Badge v-if="item.preferredAgent" variant="secondary" class="text-[9px] font-mono">{{ item.preferredAgent }}</Badge>
              <span v-if="item.targetPaneLabel" class="text-[10px] text-muted-foreground">
                → {{ item.targetPaneLabel }} ({{ item.targetDeskLabel }}, score {{ item.score }})
              </span>
            </div>
            <div class="text-xs font-mono text-foreground break-words">{{ item.text }}</div>
          </div>
          <Button variant="ghost" size="sm" class="h-6 text-[10px] text-muted-foreground shrink-0" @click="queueStore.removeItem(item.id)">
            ×
          </Button>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
