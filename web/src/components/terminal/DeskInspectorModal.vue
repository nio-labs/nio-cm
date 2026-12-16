<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useTunnelStore } from '../../stores/tunnelStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface ListeningPort {
  port: number
  address: string
  pid: number | null
  process: string
}

interface ProcessInfo {
  pid: number
  name: string
  cpu_pct: number
  mem_mb: number
}

const SYSTEM_PORTS = new Set([135, 137, 138, 139, 445])

function isSystemPort(port: number): boolean {
  return SYSTEM_PORTS.has(port)
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const tunnelStore = useTunnelStore()

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
)
const activeDeskId = computed(() => focusedPane.value?.deskId || 'local')
const activeCwd = computed(() => focusedPane.value?.cwd || '.')

const tab = ref<'ports' | 'processes' | 'logs'>('ports')
const ports = ref<ListeningPort[]>([])
const processes = ref<ProcessInfo[]>([])
const logPath = ref('server.log')
const logLines = ref<string[]>([])
const autoTail = ref(true)
const loading = ref(false)
const error = ref('')
const statusMsg = ref('')
let tailTimer: ReturnType<typeof setInterval> | null = null

async function loadOverview() {
  loading.value = true
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/inspector/overview'))
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      return
    }
    ports.value = Array.isArray(data.ports) ? data.ports : []
    processes.value = Array.isArray(data.processes) ? data.processes : []
  } catch (e: any) {
    error.value = e?.message || 'Failed to inspect desk'
  } finally {
    loading.value = false
  }
}

async function openOrTunnelPort(port: number) {
  statusMsg.value = ''
  if (activeDeskId.value === 'local') {
    window.open(`http://127.0.0.1:${port}`, '_blank', 'noopener')
    return
  }
  const desk = deskStore.getDesk(activeDeskId.value)
  try {
    const fwd = await tunnelStore.startForward({
      deskId: desk.id,
      remoteUrl: desk.url,
      token: desk.token,
      remotePort: port,
      localPort: port,
    })
    const localPort = fwd?.local_port || port
    statusMsg.value = `Tunneled :${port} → localhost:${localPort}`
    window.open(`http://127.0.0.1:${localPort}`, '_blank', 'noopener')
  } catch (e: any) {
    error.value = e?.message || 'Tunnel failed'
  }
}

async function killPid(pid: number) {
  error.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/inspector/kill'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ pid }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `Kill PID ${pid} failed`
      return
    }
    statusMsg.value = `Terminated PID ${pid}`
    await loadOverview()
  } catch (e: any) {
    error.value = e?.message || 'Kill failed'
  }
}

async function loadLogTail() {
  if (!logPath.value.trim()) return
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        activeDeskId.value,
        `/api/inspector/log-tail?cwd=${encodeURIComponent(activeCwd.value)}&path=${encodeURIComponent(logPath.value.trim())}&lines=100`
      )
    )
    const data = await res.json()
    if (res.ok && data?.ok) {
      logLines.value = Array.isArray(data.lines) ? data.lines : []
      error.value = ''
    } else if (tab.value === 'logs') {
      error.value = data?.error || 'Log not found'
    }
  } catch {
    // ignore background tail errors
  }
}

onMounted(() => {
  loadOverview()
  tailTimer = setInterval(() => {
    if (tab.value === 'logs' && autoTail.value) {
      loadLogTail()
    }
  }, 2000)
})

onUnmounted(() => {
  if (tailTimer) clearInterval(tailTimer)
})
</script>

<template>
  <AppModal
    title="Desk Process, Port & Log Inspector"
    :subtitle="`Inspecting ${deskStore.deskLabel(activeDeskId)} · ${activeCwd}`"
    maxWidthClass="max-w-3xl"
    @close="emit('close')"
  >
    <div class="space-y-3 text-xs">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-1.5">
          <Button :variant="tab === 'ports' ? 'default' : 'outline'" size="sm" @click="tab = 'ports'">
            Ports ({{ ports.length }})
          </Button>
          <Button :variant="tab === 'processes' ? 'default' : 'outline'" size="sm" @click="tab = 'processes'">
            Processes ({{ processes.length }})
          </Button>
          <Button :variant="tab === 'logs' ? 'default' : 'outline'" size="sm" @click="tab = 'logs'; loadLogTail()">
            Live Logs
          </Button>
        </div>
        <Button variant="ghost" size="sm" :disabled="loading" @click="tab === 'logs' ? loadLogTail() : loadOverview()">
          {{ loading ? 'Refreshing…' : 'Refresh' }}
        </Button>
      </div>

      <div v-if="error" class="rounded border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
        {{ error }}
      </div>
      <div v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</div>

      <!-- Listening Ports -->
      <div v-if="tab === 'ports'" class="max-h-80 overflow-y-auto space-y-1">
        <div v-if="!ports.length" class="py-6 text-center text-muted-foreground">No listening TCP ports detected.</div>
        <div
          v-for="p in ports"
          :key="p.port"
          class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/20 px-2.5 py-1.5"
        >
          <div class="flex items-center gap-2 min-w-0">
            <Badge variant="default" class="font-mono">:{{ p.port }}</Badge>
            <span class="font-mono text-muted-foreground truncate">{{ p.address }}</span>
            <span v-if="p.process" class="text-foreground truncate">{{ p.process }}</span>
            <span v-if="p.pid" class="text-[10px] text-muted-foreground">PID {{ p.pid }}</span>
          </div>
          <span v-if="isSystemPort(p.port)" class="text-[10px] text-muted-foreground px-1.5">System</span>
          <Button v-else variant="outline" size="sm" @click="openOrTunnelPort(p.port)">
            {{ activeDeskId === 'local' ? 'Open' : 'Tunnel & Open' }}
          </Button>
        </div>
      </div>

      <!-- Top Processes -->
      <div v-else-if="tab === 'processes'" class="max-h-80 overflow-y-auto space-y-1">
        <div
          v-for="pr in processes"
          :key="pr.pid"
          class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/20 px-2.5 py-1.5"
        >
          <div class="flex items-center gap-2 min-w-0">
            <Badge variant="outline" class="font-mono text-[10px]">PID {{ pr.pid }}</Badge>
            <span class="font-mono text-foreground truncate">{{ pr.name }}</span>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <span v-if="pr.cpu_pct > 0" class="text-[11px] text-muted-foreground">{{ pr.cpu_pct.toFixed(1) }}% CPU</span>
            <span class="text-[11px] text-muted-foreground">{{ pr.mem_mb }} MB</span>
            <Button variant="destructive" size="sm" @click="killPid(pr.pid)">Kill</Button>
          </div>
        </div>
      </div>

      <!-- Live Log Tail -->
      <div v-else class="space-y-2">
        <div class="flex items-center gap-2">
          <input
            v-model="logPath"
            type="text"
            placeholder="Path to log file (e.g. server.log or /tmp/app.log)"
            @keydown.enter="loadLogTail"
            class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background font-mono text-xs outline-none focus:border-primary"
          />
          <label class="flex items-center gap-1 text-[11px] text-muted-foreground cursor-pointer">
            <input v-model="autoTail" type="checkbox" class="accent-primary" />
            <span>Auto-tail</span>
          </label>
          <Button variant="default" size="sm" @click="loadLogTail">Tail</Button>
        </div>
        <div class="max-h-72 overflow-auto rounded border border-border bg-background p-2.5 font-mono text-[11px] whitespace-pre-wrap">
          <div v-for="(line, idx) in logLines" :key="idx" class="text-foreground/90">{{ line }}</div>
          <div v-if="!logLines.length" class="text-muted-foreground">No log lines loaded.</div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
