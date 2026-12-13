<script setup lang="ts">
import { computed, onMounted } from 'vue'
import TopHeader from './components/layout/TopHeader.vue'
import Sidebar from './components/layout/Sidebar.vue'
import TerminalGrid from './components/terminal/TerminalGrid.vue'
import SharedPaneGuestView from './components/terminal/SharedPaneGuestView.vue'
import PwaStatus from './components/layout/PwaStatus.vue'
import { usePwa } from './composables/usePwa'
import { useSpatialNav } from './composables/useSpatialNav'
import { useGridStore } from './stores/gridStore'
import { useWebSocket } from './composables/useWebSocket'

useSpatialNav()
const gridStore = useGridStore()
const ws = useWebSocket()
const { isOnline } = usePwa()

const shareToken = computed(() => {
  if (typeof window === 'undefined') return ''
  return new URLSearchParams(window.location.search).get('st') || ''
})

onMounted(() => {
  if (shareToken.value) return
  ws.connect()

  // Auto-spawn first default agent pane if session is empty
  if (gridStore.activePanes.length === 0) {
    gridStore.addAgentPane()
  }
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
      <TerminalGrid />
    </div>

    <!-- Reconnecting Toast Indicator -->
    <div
      v-if="isOnline && !ws.connected.value"
      class="fixed bottom-3 right-3 bg-card border border-amber-500/40 text-amber-400 text-xs px-3 py-1.5 rounded-md shadow-lg flex items-center gap-2 z-50"
    >
      <span class="w-2 h-2 rounded-full bg-amber-400 animate-ping"></span>
      {{ ws.connecting.value ? 'Connecting to NioCM daemon (:1422)...' : 'Reconnecting to NioCM daemon (:1422)...' }}
    </div>
    <PwaStatus />
  </div>
</template>
