<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useTunnelStore, type PortForwardRule } from '../../stores/tunnelStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Copy01Icon, LinkSquare01Icon, RefreshIcon } from '@hugeicons/core-free-icons'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const tunnelStore = useTunnelStore()

const remoteDesks = computed(() => deskStore.desks.filter((d) => !d.isLocal))
const selectedDeskId = ref(remoteDesks.value[0]?.id ?? '')
const remotePort = ref(3000)
const localPort = ref(3000)
const actionError = ref('')
const copiedId = ref<string | null>(null)

onMounted(() => {
  void tunnelStore.refreshForwards()
  if (!selectedDeskId.value && remoteDesks.value.length > 0) {
    selectedDeskId.value = remoteDesks.value[0].id
  }
})

function deskLabel(deskId: string): string {
  return deskStore.desks.find((d) => d.id === deskId)?.name || deskId
}

function forwardUrl(fwd: PortForwardRule): string {
  return `http://127.0.0.1:${fwd.local_port}`
}

function openForward(fwd: PortForwardRule) {
  window.open(forwardUrl(fwd), '_blank', 'noopener,noreferrer')
}

async function copyForwardUrl(fwd: PortForwardRule) {
  try {
    await navigator.clipboard.writeText(forwardUrl(fwd))
    copiedId.value = fwd.id
    setTimeout(() => {
      if (copiedId.value === fwd.id) copiedId.value = null
    }, 1500)
  } catch {}
}

async function handleStartForward() {
  const desk = remoteDesks.value.find((d) => d.id === selectedDeskId.value)
  if (!desk) {
    actionError.value = 'Select a remote Desk first.'
    return
  }
  actionError.value = ''
  try {
    await tunnelStore.startForward({
      deskId: desk.id,
      remoteUrl: desk.url,
      token: desk.token,
      remotePort: Number(remotePort.value),
      localPort: Number(localPort.value),
    })
  } catch (e: unknown) {
    actionError.value = e instanceof Error ? e.message : String(e)
  }
}

async function handleStopForward(id: string) {
  actionError.value = ''
  try {
    await tunnelStore.stopForward(id)
  } catch (e: unknown) {
    actionError.value = e instanceof Error ? e.message : String(e)
  }
}
</script>

<template>
  <AppModal
    title="Tunnel Manager"
    description="Manage active remote port forwards and 1-click local tunnels."
    max-width-class="max-w-2xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Start New Tunnel -->
      <div class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-2.5">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-foreground">New Port Forward</span>
          <span v-if="remoteDesks.length === 0" class="text-[11px] text-muted-foreground">
            Add a remote Desk in the sidebar to forward remote ports
          </span>
        </div>

        <div v-if="remoteDesks.length > 0" class="flex flex-wrap items-end gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[140px]">
            <span>Remote Desk</span>
            <select
              v-model="selectedDeskId"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            >
              <option v-for="desk in remoteDesks" :key="desk.id" :value="desk.id">
                {{ desk.name }}
              </option>
            </select>
          </label>

          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground w-24">
            <span>Remote Port</span>
            <input
              v-model.number="remotePort"
              type="number"
              min="1"
              max="65535"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs font-mono text-foreground"
            />
          </label>

          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground w-24">
            <span>Local Port</span>
            <input
              v-model.number="localPort"
              type="number"
              min="1"
              max="65535"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs font-mono text-foreground"
            />
          </label>

          <Button size="sm" @click="handleStartForward" class="h-8">
            Start Tunnel
          </Button>
        </div>

        <p v-if="actionError || tunnelStore.error" class="text-[11px] text-destructive">
          {{ actionError || tunnelStore.error }}
        </p>
      </div>

      <!-- Active Tunnels Header -->
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <span class="text-xs font-semibold text-foreground">Active Forwards</span>
          <Badge variant="outline" class="text-[10px] tabular-nums">
            {{ tunnelStore.activeCount }}
          </Badge>
        </div>
        <div class="flex items-center gap-1.5">
          <Button
            variant="ghost"
            size="sm"
            @click="tunnelStore.refreshForwards()"
            :disabled="tunnelStore.loading"
            class="h-7 px-2 text-[11px]"
          >
            <HugeiconsIcon :icon="RefreshIcon" class="w-3.5 h-3.5 mr-1" />
            Refresh
          </Button>
          <Button
            v-if="tunnelStore.activeCount > 1"
            variant="outline"
            size="sm"
            @click="tunnelStore.stopAllForwards()"
            class="h-7 px-2 text-[11px] text-destructive hover:text-destructive"
          >
            Stop All
          </Button>
        </div>
      </div>

      <!-- Active Tunnels List -->
      <div v-if="tunnelStore.forwards.length === 0" class="rounded-lg border border-dashed border-border py-8 px-4 text-center">
        <p class="text-xs font-medium text-foreground">No active port forwards</p>
        <p class="text-[11px] text-muted-foreground mt-1">
          Click any <span class="font-mono text-emerald-500">:PORT ↗</span> pill in a remote terminal pane or start a tunnel above.
        </p>
      </div>

      <div v-else class="flex flex-col gap-2 max-h-72 overflow-y-auto pr-0.5">
        <div
          v-for="fwd in tunnelStore.forwards"
          :key="fwd.id"
          class="flex items-center justify-between gap-3 rounded-lg border border-border bg-card px-3 py-2"
        >
          <div class="flex flex-col min-w-0">
            <div class="flex items-center gap-2">
              <span class="inline-block h-2 w-2 rounded-full bg-emerald-500 shrink-0" />
              <span class="text-xs font-mono font-semibold text-foreground truncate">
                127.0.0.1:{{ fwd.local_port }}
              </span>
              <span class="text-[11px] text-muted-foreground">→</span>
              <span class="text-xs font-mono text-muted-foreground">
                :{{ fwd.remote_port }}
              </span>
              <Badge variant="outline" class="text-[10px]">
                {{ deskLabel(fwd.desk_id) }}
              </Badge>
            </div>
            <span class="text-[10px] font-mono text-muted-foreground truncate mt-0.5">
              {{ forwardUrl(fwd) }}
            </span>
          </div>

          <div class="flex items-center gap-1.5 shrink-0">
            <Button
              variant="outline"
              size="sm"
              @click="copyForwardUrl(fwd)"
              class="h-7 px-2 text-[11px]"
              title="Copy local URL"
            >
              <HugeiconsIcon :icon="Copy01Icon" class="w-3 h-3 mr-1" />
              {{ copiedId === fwd.id ? 'Copied' : 'Copy' }}
            </Button>
            <Button
              variant="outline"
              size="sm"
              @click="openForward(fwd)"
              class="h-7 px-2 text-[11px]"
              title="Open in browser"
            >
              <HugeiconsIcon :icon="LinkSquare01Icon" class="w-3 h-3 mr-1" />
              Open
            </Button>
            <Button
              variant="ghost"
              size="sm"
              @click="handleStopForward(fwd.id)"
              class="h-7 px-2 text-[11px] text-destructive hover:text-destructive hover:bg-destructive/10"
            >
              Stop
            </Button>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
