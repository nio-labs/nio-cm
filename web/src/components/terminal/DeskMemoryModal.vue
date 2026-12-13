<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Robot01Icon } from '@hugeicons/core-free-icons'

interface DeskMemoryRecord {
  memory_id: string
  desk_id: string
  desk_name: string
  repo: string
  cwd: string
  timestamp_ms: number
  summary: string
  decisions: string[]
  commands: string[]
  tags: string[]
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const { sendCommand } = useWebSocket()

const query = ref('')
const selectedDeskFilter = ref('')
const loading = ref(false)
const capturing = ref(false)
const recallAnswer = ref('')
const recallEngine = ref('')
const memories = ref<DeskMemoryRecord[]>([])
const errorMsg = ref('')
const statusMsg = ref('')

const focusedPane = computed(() => {
  const id = gridStore.focusedPaneId
  return gridStore.activePanes.find((p) => p.id === id) || gridStore.activePanes[0] || null
})

function activeDeskId(): string {
  return focusedPane.value?.deskId || 'local'
}

async function fetchMemories() {
  loading.value = true
  errorMsg.value = ''
  try {
    const params = new URLSearchParams()
    if (query.value.trim()) params.set('q', query.value.trim())
    if (selectedDeskFilter.value) params.set('desk_id', selectedDeskFilter.value)
    params.set('limit', '20')
    const url = deskStore.deskHttpUrl(activeDeskId(), `/api/memory?${params.toString()}`)
    const res = await fetch(url)
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to load Desk memories'
      return
    }
    memories.value = Array.isArray(data.memories) ? data.memories : []
    if (data.config && typeof data.config.sync_enabled === 'boolean') {
      settingsStore.setSyncDeskMemory(data.config.sync_enabled)
    }
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to reach NioDB memory API'
  } finally {
    loading.value = false
  }
}

async function runRecall() {
  const q = query.value.trim()
  if (!q) {
    await fetchMemories()
    recallAnswer.value = ''
    recallEngine.value = ''
    return
  }
  loading.value = true
  errorMsg.value = ''
  try {
    const url = deskStore.deskHttpUrl(activeDeskId(), '/api/memory/recall')
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        query: q,
        desk_id: selectedDeskFilter.value || undefined,
        limit: 10,
      }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Recall query failed'
      return
    }
    recallAnswer.value = data.answer || ''
    recallEngine.value = data.engine || 'niodb'
    memories.value = Array.isArray(data.matches) ? data.matches : []
  } catch (err: any) {
    errorMsg.value = err?.message || 'Recall request failed'
  } finally {
    loading.value = false
  }
}

async function captureFocusedPane() {
  const pane = focusedPane.value
  if (!pane) {
    errorMsg.value = 'No active pane to capture.'
    return
  }
  capturing.value = true
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const desk = deskStore.getDesk(pane.deskId)
    const url = deskStore.deskHttpUrl(pane.deskId || 'local', '/api/memory/capture')
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        session_id: pane.sessionId,
        desk_id: desk.hostname || desk.id,
        desk_name: desk.name,
        cwd: pane.cwd || '~',
        lines: 80,
        force: settingsStore.syncDeskMemory,
      }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to capture pane memory'
      return
    }
    statusMsg.value = `Saved memory from Pane #${pane.sequenceId || 1} (${desk.name}).`
    await fetchMemories()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Capture request failed'
  } finally {
    capturing.value = false
  }
}

async function toggleMemorySync(enabled: boolean) {
  settingsStore.setSyncDeskMemory(enabled)
  try {
    const url = deskStore.deskHttpUrl(activeDeskId(), '/api/memory/config')
    await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sync_enabled: enabled }),
    })
  } catch (_) {}
}

function injectIntoFocusedPane(rec: DeskMemoryRecord) {
  const pane = focusedPane.value
  if (!pane) {
    errorMsg.value = 'No active pane to inject context into.'
    return
  }
  const snippet = `[Desk Memory from ${rec.desk_name} | ${rec.repo} (${rec.cwd})]: ${rec.summary}`
  sendCommand(
    'pty_write',
    {
      sessionId: pane.sessionId,
      data: snippet,
    },
    pane.deskId || 'local'
  )
  statusMsg.value = `Injected into Pane #${pane.sequenceId || 1}.`
}

async function removeMemory(memoryId: string) {
  try {
    const url = deskStore.deskHttpUrl(activeDeskId(), `/api/memory/${encodeURIComponent(memoryId)}`)
    await fetch(url, { method: 'DELETE' })
    memories.value = memories.value.filter((m) => m.memory_id !== memoryId)
  } catch (_) {}
}

function formatTime(ms: number): string {
  if (!ms) return ''
  return new Date(ms).toLocaleString()
}

onMounted(() => {
  fetchMemories()
})
</script>

<template>
  <AppModal
    title="Shared Desk Memory"
    description="Cross-machine NioDB &amp; Dolphin recall across your Desks."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="Robot01Icon" class="w-4 h-4" />
    </template>

    <div class="space-y-4">
      <!-- Opt-in Sync Banner -->
      <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 rounded-lg border border-border/70 bg-muted/40 p-3">
        <div>
          <p class="font-medium text-foreground">Sync Desk Memory to NioDB</p>
          <p class="text-[11px] text-muted-foreground">
            Opt-in (off by default). Stores compact task summaries, decisions &amp; commands—never raw PTY streams.
          </p>
        </div>
        <label class="inline-flex items-center gap-2 shrink-0 cursor-pointer">
          <input
            type="checkbox"
            :checked="settingsStore.syncDeskMemory"
            @change="toggleMemorySync(($event.target as HTMLInputElement).checked)"
            class="h-4 w-4 rounded border-border bg-background accent-primary"
          />
          <span class="text-xs font-medium text-foreground">
            {{ settingsStore.syncDeskMemory ? 'Enabled' : 'Disabled' }}
          </span>
        </label>
      </div>

      <!-- Recall Search Bar -->
      <form class="flex flex-wrap items-center gap-2" @submit.prevent="runRecall">
        <input
          v-model="query"
          type="text"
          placeholder='Ask across Desks (e.g. "What did I fix on T14 yesterday?")'
          class="flex-1 min-w-[200px] px-3 py-1.5 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary"
        />
        <select
          v-model="selectedDeskFilter"
          @change="fetchMemories"
          class="px-2.5 py-1.5 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary"
        >
          <option value="">All Desks</option>
          <option v-for="d in deskStore.desks" :key="d.id" :value="d.hostname || d.id">
            {{ d.name }}
          </option>
        </select>
        <Button type="submit" variant="default" size="sm" :disabled="loading">
          {{ loading ? 'Searching…' : 'Recall' }}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          :disabled="capturing || !focusedPane"
          @click="captureFocusedPane"
          title="Summarize &amp; save the active pane to NioDB"
        >
          {{ capturing ? 'Saving…' : 'Capture Pane' }}
        </Button>
      </form>

      <div v-if="errorMsg" class="text-[11px] text-destructive bg-destructive/10 border border-destructive/30 rounded-md px-3 py-2">
        {{ errorMsg }}
      </div>
      <div v-if="statusMsg" class="text-[11px] text-primary bg-primary/10 border border-primary/30 rounded-md px-3 py-2">
        {{ statusMsg }}
      </div>

      <!-- Dolphin / NioDB Synthesized Answer -->
      <div v-if="recallAnswer" class="rounded-lg border border-primary/30 bg-primary/5 p-3 space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[11px] font-semibold text-primary">Recall Answer</span>
          <Badge variant="outline" class="text-[10px]">{{ recallEngine === 'dolphin' ? 'Dolphin + NioDB' : 'NioDB' }}</Badge>
        </div>
        <p class="text-xs text-foreground whitespace-pre-wrap leading-relaxed">{{ recallAnswer }}</p>
      </div>

      <!-- Memory Cards -->
      <div class="max-h-72 overflow-y-auto space-y-2.5 pr-1">
        <div
          v-if="!loading && memories.length === 0"
          class="text-center py-8 text-xs text-muted-foreground border border-dashed border-border/60 rounded-lg"
        >
          No Desk memories saved yet. Enable sync above and click <strong>Capture Pane</strong> or let agents call <code>memory_save</code>.
        </div>

        <div
          v-for="rec in memories"
          :key="rec.memory_id"
          class="rounded-lg border border-border/70 bg-card p-3 space-y-2"
        >
          <div class="flex items-start justify-between gap-2">
            <div class="flex flex-wrap items-center gap-1.5">
              <Badge variant="secondary" class="text-[10px]">{{ rec.desk_name }}</Badge>
              <Badge variant="outline" class="text-[10px] font-mono">{{ rec.repo }}</Badge>
              <span class="text-[10px] text-muted-foreground font-mono">{{ rec.cwd }}</span>
            </div>
            <span class="text-[10px] text-muted-foreground shrink-0">{{ formatTime(rec.timestamp_ms) }}</span>
          </div>

          <p class="text-xs text-foreground leading-relaxed">{{ rec.summary }}</p>

          <div v-if="rec.commands?.length" class="flex flex-wrap gap-1">
            <code
              v-for="cmd in rec.commands"
              :key="cmd"
              class="px-1.5 py-0.5 rounded bg-muted text-[10px] font-mono text-muted-foreground"
            >{{ cmd }}</code>
          </div>

          <div class="flex items-center justify-end gap-2 pt-1">
            <Button
              variant="ghost"
              size="sm"
              class="h-6 text-[11px] text-muted-foreground hover:text-destructive"
              @click="removeMemory(rec.memory_id)"
            >
              Delete
            </Button>
            <Button
              variant="outline"
              size="sm"
              class="h-6 text-[11px]"
              :disabled="!focusedPane"
              @click="injectIntoFocusedPane(rec)"
            >
              Inject into Active Pane
            </Button>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <span class="mr-auto text-[10px] text-muted-foreground">Stored in ~/.nio/niodb/memories</span>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
