<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { useDeskStore } from '../../stores/deskStore'
import { useAppsStore, type OpenWindowEntry } from '../../stores/appsStore'
import { useGridStore } from '../../stores/gridStore'

const props = defineProps<{
  initialDeskId?: string
  initialQuery?: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const appsStore = useAppsStore()
const gridStore = useGridStore()

const selectedDeskId = ref(props.initialDeskId || 'local')
const tab = ref<'windows' | 'installed'>(props.initialQuery ? 'installed' : 'windows')
const searchQuery = ref(props.initialQuery || '')
const launchingId = ref<string | null>(null)
const statusMsg = ref('')

async function refresh() {
  if (tab.value === 'windows') {
    await appsStore.fetchOpenWindows(selectedDeskId.value)
  } else {
    await appsStore.fetchInstalledApps(selectedDeskId.value, searchQuery.value)
  }
}

watch([selectedDeskId, tab], () => {
  statusMsg.value = ''
  refresh()
})

onMounted(() => {
  refresh()
})

async function handleLaunch(appId: string, name: string) {
  launchingId.value = appId
  statusMsg.value = ''
  try {
    const res = await appsStore.launchApp(selectedDeskId.value, appId)
    if (res) {
      statusMsg.value = res.window
        ? `Launched ${name} (window ${res.window.window_id})`
        : `Launched ${name}`
      if (res.window) {
        streamWindow(res.window)
        return
      }
      tab.value = 'windows'
    }
  } finally {
    launchingId.value = null
  }
}

function streamWindow(w: OpenWindowEntry) {
  gridStore.addAppStreamPane({
    deskId: selectedDeskId.value,
    windowId: w.window_id,
    appName: w.process || w.title,
    title: w.title,
    viewOnly: !appsStore.allowInput,
  })
  emit('close')
}

async function handleControl(
  windowId: string,
  action: 'focus' | 'resize' | 'minimize' | 'close'
) {
  const ok = await appsStore.controlWindow(selectedDeskId.value, windowId, action, 1280, 800)
  if (ok) {
    statusMsg.value = `Sent ${action} to window ${windowId}`
  }
}
</script>

<template>
  <AppModal
    title="Desk Apps & Window Control"
    subtitle="Search, launch, and control open GUI windows on any Desk (streaming canvas arrives in Phase 2)"
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <div class="space-y-3 text-xs">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <label class="font-medium text-muted-foreground">Desk:</label>
          <select
            v-model="selectedDeskId"
            class="h-8 rounded-md border border-border bg-background px-2 text-xs outline-none focus:border-primary"
          >
            <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
              {{ d.name }}
            </option>
          </select>
        </div>

        <div class="inline-flex rounded-md border border-border bg-muted/30 p-0.5 text-[11px]">
          <button
            type="button"
            @click="tab = 'windows'"
            class="rounded px-2.5 py-1 transition-colors"
            :class="tab === 'windows' ? 'bg-background text-foreground font-medium shadow-sm' : 'text-muted-foreground'"
          >
            Open Windows
          </button>
          <button
            type="button"
            @click="tab = 'installed'"
            class="rounded px-2.5 py-1 transition-colors"
            :class="tab === 'installed' ? 'bg-background text-foreground font-medium shadow-sm' : 'text-muted-foreground'"
          >
            Launch Installed App
          </button>
        </div>
      </div>

      <div v-if="tab === 'installed'" class="flex items-center gap-2">
        <input
          v-model="searchQuery"
          type="text"
          placeholder="Search installed apps (e.g. Chrome, Code, Xcode)..."
          @keydown.enter="refresh"
          class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
        />
        <Button variant="outline" size="sm" :disabled="appsStore.loading" @click="refresh">
          Search
        </Button>
      </div>

      <div v-if="appsStore.error" class="rounded border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
        {{ appsStore.error }}
      </div>
      <div v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</div>

      <!-- Open Windows -->
      <div v-if="tab === 'windows'" class="max-h-72 overflow-y-auto space-y-1.5">
        <div v-if="appsStore.loading" class="text-muted-foreground py-4 text-center">Loading windows...</div>
        <div v-else-if="!appsStore.openWindows.length" class="text-muted-foreground py-4 text-center">
          No open shared windows found on this Desk.
        </div>
        <div
          v-for="w in appsStore.openWindows"
          :key="w.window_id"
          class="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/20 px-2.5 py-2"
        >
          <div class="min-w-0 flex-1">
            <div class="font-medium text-foreground truncate">{{ w.title }}</div>
            <div class="text-[10px] text-muted-foreground font-mono truncate">
              {{ w.process }} · pid {{ w.pid }} · id {{ w.window_id }}
            </div>
          </div>
          <div class="flex items-center gap-1 shrink-0">
            <Button variant="default" size="sm" @click="streamWindow(w)">Stream</Button>
            <Badge v-if="!appsStore.allowInput" variant="outline" class="text-[9px]">View-only</Badge>
            <template v-else>
              <Button variant="outline" size="sm" @click="handleControl(w.window_id, 'focus')">Focus</Button>
              <Button variant="outline" size="sm" @click="handleControl(w.window_id, 'resize')">1280×800</Button>
              <Button variant="ghost" size="sm" @click="handleControl(w.window_id, 'minimize')">Min</Button>
              <Button variant="destructive" size="sm" @click="handleControl(w.window_id, 'close')">Close</Button>
            </template>
          </div>
        </div>
      </div>

      <!-- Installed Apps -->
      <div v-else class="max-h-72 overflow-y-auto space-y-1.5">
        <div v-if="appsStore.loading" class="text-muted-foreground py-4 text-center">Searching installed apps...</div>
        <div v-else-if="!appsStore.installedApps.length" class="text-muted-foreground py-4 text-center">
          No matching apps found.
        </div>
        <div
          v-for="app in appsStore.installedApps"
          :key="app.id"
          class="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/20 px-2.5 py-2"
        >
          <div class="min-w-0 flex-1">
            <div class="font-medium text-foreground truncate">{{ app.name }}</div>
            <div class="text-[10px] text-muted-foreground font-mono truncate">{{ app.exec_path }}</div>
          </div>
          <Button
            variant="default"
            size="sm"
            :disabled="launchingId === app.id"
            @click="handleLaunch(app.id, app.name)"
          >
            {{ launchingId === app.id ? 'Launching...' : 'Launch' }}
          </Button>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="outline" size="sm" @click="refresh">Refresh</Button>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
