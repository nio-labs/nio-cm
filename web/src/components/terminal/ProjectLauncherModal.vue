<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface ProjectScript {
  id: string
  source: string
  name: string
  command: string
}

interface ComposeService {
  name: string
  state: string
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const ws = useWebSocket()

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
)
const activeDeskId = computed(() => focusedPane.value?.deskId || 'local')
const activeCwd = computed(() => focusedPane.value?.cwd || '.')

const scripts = ref<ProjectScript[]>([])
const composeFile = ref<string | null>(null)
const services = ref<ComposeService[]>([])
const composeOutput = ref('')
const loading = ref(false)
const busy = ref(false)
const error = ref('')

async function discover() {
  loading.value = true
  error.value = ''
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        activeDeskId.value,
        `/api/launcher/discover?cwd=${encodeURIComponent(activeCwd.value)}`
      )
    )
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      return
    }
    scripts.value = Array.isArray(data.scripts) ? data.scripts : []
    composeFile.value = data.compose_file || null
    services.value = Array.isArray(data.services) ? data.services : []
  } catch (e: any) {
    error.value = e?.message || 'Discovery failed'
  } finally {
    loading.value = false
  }
}

function runScriptInPane(script: ProjectScript) {
  const pane = gridStore.addShellPane(script.name, activeCwd.value, activeDeskId.value)
  if (pane) {
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        { sessionId: pane.sessionId, data: `${script.command}\r` },
        activeDeskId.value
      ).catch(() => {})
    }, 600)
  }
  emit('close')
}

async function runCompose(action: 'up' | 'down' | 'restart' | 'logs', service?: string) {
  busy.value = true
  error.value = ''
  composeOutput.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/launcher/compose'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        action,
        service,
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `Compose ${action} failed`
      return
    }
    composeOutput.value = data.output || `docker compose ${action} completed.`
  } catch (e: any) {
    error.value = e?.message || 'Compose action failed'
  } finally {
    busy.value = false
  }
}

onMounted(() => {
  discover()
})
</script>

<template>
  <AppModal
    title="Project Scripts & Compose Launcher"
    :subtitle="`${deskStore.deskLabel(activeDeskId)} · ${activeCwd}`"
    maxWidthClass="max-w-3xl"
    @close="emit('close')"
  >
    <div class="space-y-4 text-xs">
      <div class="flex items-center justify-between">
        <span class="text-muted-foreground">
          Detected {{ scripts.length }} script(s){{ composeFile ? ` and ${composeFile}` : '' }}
        </span>
        <Button variant="ghost" size="sm" :disabled="loading" @click="discover">
          {{ loading ? 'Scanning…' : 'Rescan' }}
        </Button>
      </div>

      <div v-if="error" class="rounded border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
        {{ error }}
      </div>

      <!-- Project Scripts -->
      <div class="space-y-1.5">
        <h3 class="font-semibold text-foreground">Project Scripts</h3>
        <div v-if="!scripts.length" class="py-3 text-muted-foreground">
          No package.json, Cargo.toml, or Makefile scripts found in {{ activeCwd }}.
        </div>
        <div class="max-h-52 overflow-y-auto space-y-1">
          <div
            v-for="s in scripts"
            :key="s.id"
            class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/20 px-2.5 py-1.5"
          >
            <div class="min-w-0 flex items-center gap-2">
              <Badge variant="outline" class="text-[9px] shrink-0">{{ s.source }}</Badge>
              <span class="font-medium text-foreground truncate">{{ s.name }}</span>
              <code class="font-mono text-[11px] text-muted-foreground truncate">{{ s.command }}</code>
            </div>
            <Button variant="outline" size="sm" @click="runScriptInPane(s)">Run in Pane</Button>
          </div>
        </div>
      </div>

      <!-- Docker Compose Services -->
      <div v-if="composeFile" class="space-y-2 border-t border-border pt-3">
        <div class="flex items-center justify-between gap-2">
          <h3 class="font-semibold text-foreground">Docker Compose ({{ composeFile }})</h3>
          <div class="flex items-center gap-1.5">
            <Button variant="default" size="sm" :disabled="busy" @click="runCompose('up')">Up -d</Button>
            <Button variant="outline" size="sm" :disabled="busy" @click="runCompose('restart')">Restart</Button>
            <Button variant="destructive" size="sm" :disabled="busy" @click="runCompose('down')">Down</Button>
          </div>
        </div>
        <div class="space-y-1">
          <div
            v-for="svc in services"
            :key="svc.name"
            class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/20 px-2.5 py-1.5"
          >
            <span class="font-mono font-medium text-foreground">{{ svc.name }}</span>
            <div class="flex items-center gap-1.5">
              <Button variant="outline" size="sm" :disabled="busy" @click="runCompose('up', svc.name)">Up</Button>
              <Button variant="ghost" size="sm" :disabled="busy" @click="runCompose('restart', svc.name)">Restart</Button>
              <Button variant="ghost" size="sm" :disabled="busy" @click="runCompose('logs', svc.name)">Logs</Button>
            </div>
          </div>
        </div>
        <pre v-if="composeOutput" class="max-h-36 overflow-auto rounded border border-border bg-background p-2 font-mono text-[11px] whitespace-pre-wrap">{{ composeOutput }}</pre>
      </div>
    </div>

    <template #footer>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
