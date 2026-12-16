<script setup lang="ts">
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref } from 'vue'
import TopHeader from './components/layout/TopHeader.vue'
import Sidebar from './components/layout/Sidebar.vue'
import TerminalGrid from './components/terminal/TerminalGrid.vue'
import SharedPaneGuestView from './components/terminal/SharedPaneGuestView.vue'
import PwaStatus from './components/layout/PwaStatus.vue'
const FileExplorerSidebar = defineAsyncComponent(() => import('./components/terminal/FileExplorerSidebar.vue'))
const QuickMacroBar = defineAsyncComponent(() => import('./components/terminal/QuickMacroBar.vue'))
import { usePwa } from './composables/usePwa'
import { useSpatialNav } from './composables/useSpatialNav'
import { useGridStore } from './stores/gridStore'
import { useDeskStore } from './stores/deskStore'
import { useWebSocket } from './composables/useWebSocket'

useSpatialNav()
const gridStore = useGridStore()
const deskStore = useDeskStore()
const ws = useWebSocket()
const { isOnline } = usePwa()

interface PendingPair {
  request_id: string
  requester_name: string
  requester_os: string
}
const pendingPairs = ref<PendingPair[]>([])
const showFileExplorer = ref(false)
const showMacroBar = ref(true)
let pairPollTimer: ReturnType<typeof setInterval> | null = null

function handleToggleFilesEvent() {
  showFileExplorer.value = !showFileExplorer.value
}

function handleToggleMacrosEvent() {
  showMacroBar.value = !showMacroBar.value
}

async function pollPendingPairs() {
  if (!ws.connected.value) return
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/discovery/pending'))
    const data = await res.json()
    if (data?.ok && Array.isArray(data.requests)) {
      pendingPairs.value = data.requests
    }
  } catch (_) {}
}

async function respondPair(requestId: string, approve: boolean) {
  try {
    await fetch(deskStore.deskHttpUrl('local', '/api/discovery/respond'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: requestId, approve }),
    })
    pendingPairs.value = pendingPairs.value.filter((r) => r.request_id !== requestId)
  } catch (_) {}
}

const shareToken = computed(() => {
  if (typeof window === 'undefined') return ''
  return new URLSearchParams(window.location.search).get('st') || ''
})

onMounted(() => {
  window.addEventListener('nio:toggle-files', handleToggleFilesEvent)
  window.addEventListener('nio:toggle-macros', handleToggleMacrosEvent)
  if (shareToken.value) return
  ws.connect()
  pairPollTimer = setInterval(pollPendingPairs, 4000)

  // Auto-spawn first default agent pane if session is empty
  if (gridStore.activePanes.length === 0) {
    gridStore.addAgentPane()
  }
})

onUnmounted(() => {
  window.removeEventListener('nio:toggle-files', handleToggleFilesEvent)
  window.removeEventListener('nio:toggle-macros', handleToggleMacrosEvent)
  if (pairPollTimer) clearInterval(pairPollTimer)
})
</script>

<template>
  <SharedPaneGuestView v-if="shareToken" :shareToken="shareToken" />
  <div v-else class="h-dvh w-screen flex flex-col bg-background text-foreground overflow-hidden font-sans" style="padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left)">
    <!-- Top Command Navigation Header -->
    <TopHeader />

    <!-- Main Workspace: Sidebar + Grid -->
    <div class="flex-1 flex w-full min-h-0 overflow-hidden">
      <Sidebar />
      <FileExplorerSidebar v-if="showFileExplorer" @close="showFileExplorer = false" />
      <TerminalGrid />
    </div>

    <QuickMacroBar v-if="showMacroBar" @close="showMacroBar = false" />

    <!-- Incoming Desk Discovery Pair Requests -->
    <div
      v-if="pendingPairs.length > 0"
      class="fixed bottom-3 left-3 z-50 space-y-2 max-w-xs"
    >
      <div
        v-for="req in pendingPairs"
        :key="req.request_id"
        class="rounded-lg border border-primary/40 bg-card p-3 shadow-xl space-y-2 text-xs"
      >
        <div>
          <p class="font-semibold text-foreground">Incoming Desk Request</p>
          <p class="text-[11px] text-muted-foreground">
            <strong>{{ req.requester_name }}</strong> ({{ req.requester_os }}) wants to pair with this Desk.
          </p>
        </div>
        <div class="flex items-center justify-end gap-2">
          <button
            type="button"
            class="px-2.5 py-1 rounded border border-border text-[11px] text-muted-foreground hover:text-foreground"
            @click="respondPair(req.request_id, false)"
          >
            Reject
          </button>
          <button
            type="button"
            class="px-2.5 py-1 rounded bg-primary text-primary-foreground text-[11px] font-medium"
            @click="respondPair(req.request_id, true)"
          >
            Accept
          </button>
        </div>
      </div>
    </div>

    <!-- Reconnecting Toast Indicator -->
    <div
      v-if="isOnline && !ws.connected.value"
      class="fixed bottom-12 right-3 bg-card border border-amber-500/40 text-amber-400 text-xs px-3 py-1.5 rounded-md shadow-lg flex items-center gap-2 z-50"
    >
      <span class="w-2 h-2 rounded-full bg-amber-400 animate-ping"></span>
      {{ ws.connecting.value ? 'Connecting to NioCM daemon (:1422)...' : 'Reconnecting to NioCM daemon (:1422)...' }}
    </div>
    <PwaStatus />
  </div>
</template>
