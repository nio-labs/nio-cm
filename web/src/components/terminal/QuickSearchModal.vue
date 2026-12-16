<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface HistoryItem {
  id: string
  command: string
  cwd: string
  desk_id: string
  desk_name: string
  status: string
  timestamp_ms: number
}

const props = defineProps<{
  initialMode: 'files' | 'history'
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'openFile', path: string, deskId: string): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const ws = useWebSocket()

const mode = ref<'files' | 'history'>(props.initialMode)
const query = ref('')
const selectedIndex = ref(0)
const inputEl = ref<HTMLInputElement | null>(null)
const loading = ref(false)
const fileResults = ref<string[]>([])
const historyResults = ref<HistoryItem[]>([])

const focusedPane = computed(() => {
  const id = gridStore.focusedPaneId
  return gridStore.activePanes.find((p) => p.id === id) || gridStore.activePanes[0] || null
})

async function fetchResults() {
  loading.value = true
  try {
    if (mode.value === 'files') {
      const pane = focusedPane.value
      const cwd = pane?.cwd && pane.cwd !== '~' ? pane.cwd : '.'
      const deskId = pane?.deskId || 'local'
      const params = new URLSearchParams({ cwd, limit: '200' })
      if (query.value.trim()) params.set('q', query.value.trim())
      const res = await fetch(deskStore.deskHttpUrl(deskId, `/api/files/tree?${params.toString()}`))
      const data = await res.json()
      fileResults.value = data?.ok && Array.isArray(data.files) ? data.files : []
    } else {
      const params = new URLSearchParams({ limit: '80' })
      if (query.value.trim()) params.set('q', query.value.trim())
      const res = await fetch(deskStore.deskHttpUrl('local', `/api/history?${params.toString()}`))
      const data = await res.json()
      historyResults.value = data?.ok && Array.isArray(data.history) ? data.history : []
    }
  } catch (_) {}
  finally {
    loading.value = false
    selectedIndex.value = 0
  }
}

watch([mode, query], () => {
  fetchResults()
})

const itemCount = computed(() =>
  mode.value === 'files' ? fileResults.value.length : historyResults.value.length
)

function selectFile(relPath: string) {
  const pane = focusedPane.value
  const deskId = pane?.deskId || 'local'
  const baseCwd = pane?.cwd && pane.cwd !== '~' ? pane.cwd.replace(/[/\\]+$/, '') : ''
  const fullPath = baseCwd ? `${baseCwd}/${relPath}` : relPath
  emit('openFile', fullPath, deskId)
  emit('close')
}

function selectHistory(item: HistoryItem, submit = true) {
  const pane = focusedPane.value
  if (!pane) return
  ws.sendCommand(
    'pty_write',
    { sessionId: pane.sessionId, data: submit ? `${item.command}\r` : item.command },
    pane.deskId || 'local'
  )
  emit('close')
}

function handleKeydown(ev: KeyboardEvent) {
  if (ev.key === 'Escape') {
    ev.preventDefault()
    emit('close')
  } else if (ev.key === 'ArrowDown' && itemCount.value > 0) {
    ev.preventDefault()
    selectedIndex.value = (selectedIndex.value + 1) % itemCount.value
  } else if (ev.key === 'ArrowUp' && itemCount.value > 0) {
    ev.preventDefault()
    selectedIndex.value = (selectedIndex.value - 1 + itemCount.value) % itemCount.value
  } else if (ev.key === 'Enter' && itemCount.value > 0) {
    ev.preventDefault()
    if (mode.value === 'files') {
      selectFile(fileResults.value[selectedIndex.value])
    } else {
      selectHistory(historyResults.value[selectedIndex.value], !ev.shiftKey)
    }
  }
}

watch(
  () => props.initialMode,
  (next) => {
    mode.value = next
    query.value = ''
  }
)

onMounted(async () => {
  await nextTick()
  inputEl.value?.focus()
  await fetchResults()
})
</script>

<template>
  <Teleport to="body">
    <div
      class="fixed inset-0 z-50 flex items-start justify-center bg-black/60 backdrop-blur-sm pt-[12vh] px-4"
      @click.self="emit('close')"
    >
      <div
        class="w-full max-w-xl rounded-xl border border-border ring-1 ring-white/10 bg-card shadow-2xl overflow-hidden"
        @keydown="handleKeydown"
      >
      <div class="flex items-center gap-2 border-b border-border/70 px-3 py-2">
        <div class="flex items-center gap-1 rounded-md bg-muted/60 p-0.5 text-[10px]">
          <button
            type="button"
            @click="mode = 'files'; query = ''"
            class="px-2 py-1 rounded font-medium transition-colors"
            :class="mode === 'files' ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground'"
          >
            Files (Ctrl+P)
          </button>
          <button
            type="button"
            @click="mode = 'history'; query = ''"
            class="px-2 py-1 rounded font-medium transition-colors"
            :class="mode === 'history' ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground'"
          >
            History (Ctrl+H)
          </button>
        </div>
        <input
          ref="inputEl"
          v-model="query"
          type="text"
          :placeholder="mode === 'files' ? 'Fuzzy find file in active Desk cwd…' : 'Search commands across all Desks…'"
          class="flex-1 bg-transparent text-xs text-foreground placeholder:text-muted-foreground outline-none font-mono"
        />
        <kbd class="px-1.5 py-0.5 rounded bg-muted text-[10px] text-muted-foreground">Esc</kbd>
      </div>

      <div class="max-h-80 overflow-y-auto p-1.5 space-y-0.5">
        <div v-if="loading && itemCount === 0" class="px-3 py-6 text-center text-xs text-muted-foreground">
          Searching…
        </div>
        <div v-else-if="itemCount === 0" class="px-3 py-6 text-center text-xs text-muted-foreground">
          {{ mode === 'files' ? 'No matching files in active working directory.' : 'No recorded commands yet.' }}
        </div>

        <template v-if="mode === 'files'">
          <button
            v-for="(f, idx) in fileResults"
            :key="f"
            type="button"
            @mouseenter="selectedIndex = idx"
            @click="selectFile(f)"
            class="flex w-full items-center justify-between gap-2 rounded-lg px-3 py-1.5 text-left text-xs font-mono transition-colors"
            :class="idx === selectedIndex ? 'bg-primary/12 text-foreground' : 'text-foreground/85 hover:bg-muted/70'"
          >
            <span class="truncate">{{ f }}</span>
            <span class="text-[10px] text-muted-foreground shrink-0">Open</span>
          </button>
        </template>

        <template v-else>
          <div
            v-for="(h, idx) in historyResults"
            :key="h.id"
            @mouseenter="selectedIndex = idx"
            class="flex items-center justify-between gap-2 rounded-lg px-3 py-1.5 text-left transition-colors"
            :class="idx === selectedIndex ? 'bg-primary/12 text-foreground' : 'text-foreground/85 hover:bg-muted/70'"
          >
            <button type="button" class="min-w-0 flex-1 text-left" @click="selectHistory(h, true)">
              <div class="text-xs font-mono truncate">{{ h.command }}</div>
              <div class="text-[10px] text-muted-foreground truncate">
                {{ h.desk_name }} · {{ h.cwd }}
              </div>
            </button>
            <div class="flex items-center gap-1 shrink-0">
              <Badge variant="outline" class="text-[9px]">{{ h.desk_name }}</Badge>
              <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="selectHistory(h, false)">
                Insert
              </Button>
            </div>
          </div>
        </template>
      </div>
    </div>
    </div>
  </Teleport>
</template>
