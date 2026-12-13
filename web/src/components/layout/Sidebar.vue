<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useSessionStore } from '../../stores/sessionStore'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import { MAX_WORKSPACES } from '../../stores/sessionStore'
import { HugeiconsIcon } from '@hugeicons/vue'
import { FolderManagementIcon, Add01Icon, Delete02Icon, ArrowRight01Icon, PanelLeftCloseIcon, PanelLeftOpenIcon, LaptopAddIcon, ComputerActivityIcon } from '@hugeicons/core-free-icons'

const sessionStore = useSessionStore()
const deskStore = useDeskStore()
const gridStore = useGridStore()
const ws = useWebSocket()

const showAddDeskModal = ref(false)
const detailDeskId = ref<string | null>(null)
const detailDesk = computed(() => (detailDeskId.value ? deskStore.getDesk(detailDeskId.value) : null))

interface PortForwardItem {
  id: string
  desk_id: string
  remote_port: number
  local_port: number
}
const portForwards = ref<PortForwardItem[]>([])
const fwdRemotePort = ref<number>(3000)
const fwdLocalPort = ref<number>(3000)
const fwdError = ref('')

async function refreshPortForwards() {
  if (!ws.isConnected('local').value) return
  try {
    const res = await ws.sendCommand('port_forward_list', {}, 'local')
    portForwards.value = res?.forwards || []
  } catch (_) {}
}

watch(detailDeskId, (id) => {
  fwdError.value = ''
  if (id) {
    void refreshPortForwards()
  }
})

const deskForwards = computed(() => {
  if (!detailDesk.value) return []
  return portForwards.value.filter((f) => f.desk_id === detailDesk.value!.id)
})

async function startPortForward() {
  if (!detailDesk.value) return
  fwdError.value = ''
  try {
    await ws.sendCommand(
      'port_forward_start',
      {
        deskId: detailDesk.value.id,
        remoteUrl: detailDesk.value.url,
        token: detailDesk.value.token,
        remotePort: Number(fwdRemotePort.value),
        localPort: Number(fwdLocalPort.value),
      },
      'local'
    )
    await refreshPortForwards()
  } catch (e: any) {
    fwdError.value = String(e)
  }
}

async function stopPortForward(id: string) {
  fwdError.value = ''
  try {
    await ws.sendCommand('port_forward_stop', { id }, 'local')
    await refreshPortForwards()
  } catch (e: any) {
    fwdError.value = String(e)
  }
}

const sidebarWidth = ref(
  Math.min(420, Math.max(180, Number(localStorage.getItem('niocm_sidebar_width')) || 224))
)
const isResizingSidebar = ref(false)

function startSidebarResize(e: PointerEvent) {
  if (isCollapsed.value) return
  e.preventDefault()
  isResizingSidebar.value = true
  const onMove = (ev: PointerEvent) => {
    sidebarWidth.value = Math.min(420, Math.max(180, ev.clientX))
  }
  const onUp = () => {
    isResizingSidebar.value = false
    localStorage.setItem('niocm_sidebar_width', String(sidebarWidth.value))
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
}

onUnmounted(() => {
  isResizingSidebar.value = false
})
const pairInput = ref('')
const deskName = ref('')
const deskAlias = ref('')
const deskUrl = ref('')
const deskToken = ref('')
const deskError = ref('')

onMounted(() => {
  deskStore.remoteDesks.forEach((d) => ws.connect(d.id))
})

watch(
  () => sessionStore.activeSessionId,
  () => {
    deskStore.remoteDesks.forEach((d) => ws.connect(d.id))
  }
)

function applyPairJson() {
  const raw = pairInput.value.trim()
  if (!raw) return
  try {
    const parsed = JSON.parse(raw)
    if (parsed.name) deskName.value = String(parsed.name)
    if (parsed.url) deskUrl.value = String(parsed.url)
    if (parsed.token) deskToken.value = String(parsed.token)
    deskError.value = ''
  } catch {
    deskError.value = 'Invalid pairing JSON (expected {"name","url","token"})'
  }
}

function submitAddDesk() {
  if (!deskUrl.value.trim()) {
    deskError.value = 'WebSocket URL is required'
    return
  }
  const added = deskStore.addDesk({
    name: deskName.value.trim() || 'Remote Desk',
    alias: deskAlias.value.trim() || undefined,
    url: deskUrl.value.trim(),
    token: deskToken.value.trim() || undefined,
  })
  ws.connect(added.id)
  pairInput.value = ''
  deskName.value = ''
  deskAlias.value = ''
  deskUrl.value = ''
  deskToken.value = ''
  deskError.value = ''
  showAddDeskModal.value = false
}

function removeRemoteDesk(id: string) {
  ws.disconnect(id)
  deskStore.removeDesk(id)
}

const isCollapsed = ref(localStorage.getItem('niocm_sidebar_collapsed') === 'true')
watch(isCollapsed, (collapsed) => {
  localStorage.setItem('niocm_sidebar_collapsed', String(collapsed))
})
const editingId = ref<string | null>(null)
const editName = ref('')
const editInput = ref<HTMLInputElement | null>(null)
function setEditInput(element: unknown, id: string) {
  if (id === editingId.value && element instanceof HTMLInputElement) {
    editInput.value = element
  }
}
async function startEdit(id: string, currentName: string) {
  editingId.value = id
  editName.value = currentName
  await nextTick()
  editInput.value?.focus()
  editInput.value?.select()
}

function saveEdit() {
  if (editingId.value && editName.value.trim()) {
    sessionStore.renameSession(editingId.value, editName.value.trim())
  }
  editingId.value = null
}
</script>

<template>
  <aside 
    :style="isCollapsed ? undefined : { width: `${sidebarWidth}px` }"
    :class="[
      'relative border-r border-border bg-card/60 flex flex-col justify-between select-none shrink-0 text-xs',
      isResizingSidebar ? '' : 'transition-all duration-300',
      isCollapsed ? 'w-12 items-center' : ''
    ]"
  >
    <div
      v-if="!isCollapsed"
      @pointerdown="startSidebarResize"
      title="Drag to resize sidebar"
      class="absolute top-0 right-0 bottom-0 w-1 cursor-col-resize z-20 hover:bg-primary/40 active:bg-primary/60 transition-colors"
    ></div>
    <!-- Sessions Section -->
    <div
      class="p-2 space-y-3 flex-1 w-full flex flex-col"
      :class="isCollapsed ? 'items-center overflow-hidden' : 'overflow-y-auto overflow-x-hidden'"
    >
      <div :class="['flex items-center justify-between border-b border-border pb-2 shrink-0', isCollapsed ? 'flex-col gap-2 px-0 pt-1 w-full' : 'border-x border-x-transparent pt-1']">
        <span 
          v-if="!isCollapsed" 
          class="text-[10px] font-medium text-muted-foreground uppercase tracking-[0.14em] flex items-center gap-2"
        >
          <span class="w-6 h-6 rounded-md bg-primary/10 text-primary flex items-center justify-center">
            <HugeiconsIcon :icon="FolderManagementIcon" class="w-3.5 h-3.5" />
          </span>
          Workspaces
        </span>
        <div class="flex items-center gap-1 shrink-0">
          <Button
            v-if="!isCollapsed"
            variant="ghost"
            size="sm"
            @click.stop="sessionStore.createSession('Default Workspace')"
            :disabled="sessionStore.sessions.length >= MAX_WORKSPACES"
            class="h-6 px-2 rounded-full border border-primary/20 bg-primary/10 text-primary hover:bg-primary/15 hover:text-primary text-[10px] gap-1 shrink-0"
            :title="sessionStore.sessions.length >= MAX_WORKSPACES ? `Workspace limit reached (${MAX_WORKSPACES})` : 'New Workspace'"
          >
            <HugeiconsIcon :icon="Add01Icon" class="w-3 h-3" />
            New
          </Button>
        </div>
      </div>

      <Button 
        v-if="isCollapsed"
        variant="ghost"
        size="icon"
        class="w-8 h-8 rounded-full text-primary hover:bg-primary/10 hover:text-primary shrink-0"
        @click="sessionStore.createSession('Default Workspace')"
        :disabled="sessionStore.sessions.length >= MAX_WORKSPACES"
        :title="sessionStore.sessions.length >= MAX_WORKSPACES ? `Workspace limit reached (${MAX_WORKSPACES})` : 'New Workspace'"
      >
        <HugeiconsIcon :icon="Add01Icon" class="w-4 h-4 text-primary" />
      </Button>

      <!-- Session list -->
      <div :class="['space-y-0.5 pt-3 w-full', isCollapsed ? 'flex flex-col items-center gap-2' : '']">
        <div
          v-for="s in sessionStore.sessions"
          :key="s.id"
          @click="sessionStore.switchSession(s.id)"
          @dblclick.stop="startEdit(s.id, s.name)"
          :class="[
            'group flex items-center justify-between rounded-md cursor-pointer transition-colors',
            isCollapsed ? 'py-3 px-1 w-8 justify-center flex-col' : 'px-2.5 py-1.5 w-full',
            sessionStore.activeSessionId === s.id
              ? 'bg-secondary/40 text-foreground font-normal shadow-xs border border-border border-l-2 border-l-primary'
              : 'border border-transparent text-muted-foreground hover:bg-muted/60 hover:text-foreground'
          ]"
        >
          <div :class="['flex items-center gap-2', isCollapsed ? 'flex-col w-full' : 'truncate flex-1 pr-2']">
            <span :class="['flex items-center justify-center shrink-0', isCollapsed ? 'w-2 h-2 mb-1' : 'w-3.5 h-3.5']">
              <span
                :class="[
                  'rounded-full',
                  isCollapsed ? 'w-2 h-2' : 'w-1.5 h-1.5',
                  sessionStore.activeSessionId === s.id ? 'bg-primary' : 'bg-muted-foreground/40'
                ]"
              ></span>
            </span>

            <template v-if="!isCollapsed">
              <input
                v-if="editingId === s.id"
                :ref="(element) => setEditInput(element, s.id)"
                v-model="editName"
                @blur="saveEdit"
                @keyup.enter="saveEdit"
                @click.stop
                @dblclick.stop
                class="h-5 px-1 bg-background border border-primary rounded text-[11px] outline-none w-full"
              />
              <span v-else class="truncate" title="Double click to rename">{{ s.name }}</span>
            </template>
            <template v-else>
              <span 
                class="whitespace-nowrap leading-none tracking-wide font-medium text-[10px]"
                style="writing-mode: vertical-rl; transform: rotate(180deg);"
                title="Click to switch session"
              >{{ s.name }}</span>
            </template>
          </div>

          <div v-if="!isCollapsed" class="flex items-center gap-1 shrink-0">
            <Button
              v-if="sessionStore.sessions.length > 1"
              variant="ghost"
              size="icon"
              @click.stop="sessionStore.deleteSession(s.id)"
              title="Delete session"
              class="h-5 w-5 opacity-0 group-hover:opacity-100 text-muted-foreground hover:text-destructive"
            >
              <HugeiconsIcon :icon="Delete02Icon" class="w-3 h-3" />
            </Button>
            <HugeiconsIcon :icon="ArrowRight01Icon"
              v-if="sessionStore.activeSessionId === s.id" 
              class="w-3 h-3 text-muted-foreground" 
            />
          </div>
        </div>
      </div>

      <!-- Multi-Desk Machines Section -->
      <div v-if="!isCollapsed" class="pt-4 mt-2 border-t border-border/70 space-y-2 w-full">
        <div class="flex items-center justify-between px-0.5">
          <span class="text-[10px] font-medium text-muted-foreground uppercase tracking-[0.14em]">
            Desks
          </span>
          <Button
            variant="ghost"
            size="sm"
            @click.stop="showAddDeskModal = true"
            class="h-5 px-1.5 rounded-full border border-border bg-muted/40 text-muted-foreground hover:text-foreground text-[10px] gap-0.5"
            title="Add remote Desk (Tailscale, Cloudflared, Railway, LAN)"
          >
            <HugeiconsIcon :icon="Add01Icon" class="w-2.5 h-2.5" />
            Add
          </Button>
        </div>

        <div class="space-y-0.5">
          <div
            v-for="d in deskStore.desks"
            :key="d.id"
            @click="gridStore.addAgentPane(undefined, undefined, d.id)"
            :title="`Click to spawn pane on ${d.name} (${d.url})`"
            class="group rounded-md px-2 py-1.5 text-[11px] text-muted-foreground hover:bg-muted/60 hover:text-foreground cursor-pointer transition-colors"
          >
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-2 min-w-0 flex-1 pr-1">
                <span
                  class="w-1.5 h-1.5 rounded-full shrink-0"
                  :class="ws.isConnected(d.id).value ? 'bg-emerald-500' : ws.isConnecting(d.id).value ? 'bg-amber-500 animate-pulse' : 'bg-muted-foreground/40'"
                ></span>
                <span class="truncate text-foreground/90">{{ d.isLocal && d.hostname ? d.hostname : d.name }}</span>
                <span
                  v-if="d.isLocal"
                  class="shrink-0 rounded bg-primary/10 px-1 py-0.2 text-[9px] font-medium text-primary"
                  title="This machine"
                >this</span>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <span v-if="d.os" class="text-[9px] text-muted-foreground/70 font-mono">
                  {{ d.os === 'windows' ? 'win' : d.os === 'darwin' ? 'mac' : 'lin' }}
                </span>
                <Button
                  variant="ghost"
                  size="icon"
                  @click.stop="detailDeskId = d.id"
                  title="Desk details"
                  class="h-4 w-4 opacity-0 group-hover:opacity-100 text-muted-foreground hover:text-primary"
                >
                  <HugeiconsIcon :icon="ComputerActivityIcon" class="w-2.5 h-2.5" />
                </Button>
                <Button
                  v-if="!d.isLocal"
                  variant="ghost"
                  size="icon"
                  @click.stop="removeRemoteDesk(d.id)"
                  title="Remove Desk"
                  class="h-4 w-4 opacity-0 group-hover:opacity-100 text-muted-foreground hover:text-destructive"
                >
                  <HugeiconsIcon :icon="Delete02Icon" class="w-2.5 h-2.5" />
                </Button>
              </div>
            </div>
            <div
              v-if="d.telemetry && d.telemetry.mem_total_mb > 0"
              class="mt-1 pl-3.5 flex items-center gap-2 text-[9px] font-mono text-muted-foreground/75 tabular-nums"
            >
              <span>CPU {{ d.telemetry.cpu_percent }}%</span>
              <span>RAM {{ Math.round((d.telemetry.mem_used_mb / d.telemetry.mem_total_mb) * 100) }}%</span>
              <span v-if="d.telemetry.disk_free_gb > 0">{{ d.telemetry.disk_free_gb }}G free</span>
            </div>
          </div>
        </div>
      </div>
    </div>

    <AppModal
      v-if="showAddDeskModal"
      title="Add Remote Desk"
      description="Connect a machine via Tailscale, Cloudflared, Railway, or LAN."
      @close="showAddDeskModal = false"
    >
      <template #icon><HugeiconsIcon :icon="LaptopAddIcon" class="w-4 h-4" /></template>
      <div class="space-y-4">
        <div class="space-y-1.5">
          <label class="block font-medium text-foreground">Quick pair (paste niocm --pair JSON)</label>
          <div class="flex items-center gap-2">
            <input
              v-model="pairInput"
              @input="applyPairJson"
              type="text"
              placeholder='{"name":"macbook","url":"ws://...","token":"niocm_..."}'
              class="min-w-0 flex-1 h-8 px-2.5 rounded-md border border-border bg-muted/30 text-foreground text-[11px] font-mono outline-none focus:border-primary"
            />
          </div>
        </div>

        <div v-if="deskStore.tailscalePeers.length" class="space-y-1.5">
          <label class="block font-medium text-foreground">Tailscale peers</label>
          <div class="max-h-24 overflow-y-auto rounded-md border border-border bg-muted/20 p-1 space-y-0.5">
            <button
              v-for="p in deskStore.tailscalePeers"
              :key="p.id"
              type="button"
              @click="deskName = p.hostname; deskUrl = p.ws_url"
              class="flex w-full items-center justify-between rounded px-2 py-1 text-left text-[11px] hover:bg-muted"
            >
              <span class="flex items-center gap-1.5 truncate">
                <span class="w-1.5 h-1.5 rounded-full" :class="p.online ? 'bg-emerald-500' : 'bg-muted-foreground/40'"></span>
                <span class="truncate text-foreground">{{ p.hostname }}</span>
              </span>
              <span class="text-[10px] text-muted-foreground font-mono">{{ p.os }}</span>
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <div class="space-y-1.5">
            <label class="block font-medium text-foreground">Desk name</label>
            <input
              v-model="deskName"
              type="text"
              placeholder="e.g. MacBook Air M1, T14"
              class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary"
            />
          </div>
          <div class="space-y-1.5">
            <label class="block font-medium text-foreground">@alias (optional)</label>
            <input
              v-model="deskAlias"
              type="text"
              placeholder="e.g. m1, gpu, prod"
              class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
            />
          </div>
        </div>

        <div class="space-y-2">
          <label class="block font-medium text-foreground">WebSocket URL</label>
          <input
            v-model="deskUrl"
            type="text"
            placeholder="ws://100.x.y.z:1422/ws or wss://app.up.railway.app/ws"
            class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
          />
        </div>

        <div class="space-y-2">
          <label class="block font-medium text-foreground">Token (optional, NIOCM_TOKEN)</label>
          <input
            v-model="deskToken"
            type="password"
            placeholder="niocm_..."
            class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
          />
        </div>

        <div v-if="deskError" class="text-[11px] text-destructive">{{ deskError }}</div>
      </div>

      <template #footer>
        <Button variant="ghost" size="sm" @click="showAddDeskModal = false">Cancel</Button>
        <Button variant="default" size="sm" @click="submitAddDesk">Connect Desk</Button>
      </template>
    </AppModal>

    <AppModal
      v-if="detailDesk"
      :title="detailDesk.isLocal && detailDesk.hostname ? detailDesk.hostname : detailDesk.name"
      description="Machine telemetry & connection details."
      @close="detailDeskId = null"
    >
      <template #icon><HugeiconsIcon :icon="ComputerActivityIcon" class="w-4 h-4" /></template>
      <div class="space-y-2.5 text-xs">
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Status</span>
          <span class="flex items-center gap-1.5 font-medium text-foreground">
            <span
              class="w-2 h-2 rounded-full"
              :class="ws.isConnected(detailDesk.id).value ? 'bg-emerald-500' : ws.isConnecting(detailDesk.id).value ? 'bg-amber-500' : 'bg-muted-foreground/40'"
            ></span>
            {{ ws.isConnected(detailDesk.id).value ? 'Connected' : ws.isConnecting(detailDesk.id).value ? 'Connecting…' : 'Offline' }}
          </span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Machine name</span>
          <span class="font-mono text-foreground">{{ detailDesk.hostname || detailDesk.name }}</span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Machine type</span>
          <span class="text-foreground">{{ detailDesk.machine_type || (detailDesk.isLocal ? 'Local Host' : 'Remote Host') }}</span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">OS / Arch</span>
          <span class="font-mono text-foreground">{{ detailDesk.os || 'unknown' }}{{ detailDesk.arch ? ` (${detailDesk.arch})` : '' }}</span>
        </div>
        <div v-if="detailDesk.cpu_cores" class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">CPU cores</span>
          <span class="font-mono text-foreground">{{ detailDesk.cpu_cores }}</span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Transport</span>
          <span class="uppercase text-[10px] font-medium px-1.5 py-0.5 rounded bg-muted text-foreground">{{ detailDesk.transport }}</span>
        </div>
        <div class="flex items-center justify-between gap-4 py-1.5 border-b border-border/50">
          <span class="text-muted-foreground shrink-0">Endpoint</span>
          <span class="font-mono text-[11px] text-foreground truncate">{{ detailDesk.url }}</span>
        </div>
        <div v-if="detailDesk.version" class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">NioCM daemon</span>
          <span class="font-mono text-foreground">v{{ detailDesk.version }}</span>
        </div>
        <div v-if="detailDesk.auth_required !== undefined" class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Token auth</span>
          <span class="text-foreground">{{ detailDesk.auth_required ? 'Required' : 'Open (local)' }}</span>
        </div>

        <div class="pt-2 space-y-2">
          <div class="font-medium text-foreground">Port Forwarding (TCP-over-WS)</div>
          <div class="flex items-center gap-2">
            <input
              v-model.number="fwdRemotePort"
              type="number"
              min="1"
              max="65535"
              placeholder="Remote"
              class="w-24 h-8 px-2 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
              aria-label="Remote port"
            />
            <span class="text-muted-foreground">→</span>
            <input
              v-model.number="fwdLocalPort"
              type="number"
              min="1"
              max="65535"
              placeholder="Local"
              class="w-24 h-8 px-2 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
              aria-label="Local port"
            />
            <Button variant="outline" size="sm" class="h-8 ml-auto" @click="startPortForward">Forward</Button>
          </div>
          <div v-if="fwdError" class="text-[11px] text-destructive">{{ fwdError }}</div>
          <div v-if="deskForwards.length" class="space-y-1">
            <div
              v-for="f in deskForwards"
              :key="f.id"
              class="flex items-center justify-between rounded-md border border-border/60 bg-muted/30 px-2.5 py-1.5 text-[11px]"
            >
              <a
                :href="`http://localhost:${f.local_port}`"
                target="_blank"
                rel="noopener"
                class="font-mono text-primary hover:underline"
              >
                :{{ f.remote_port }} → localhost:{{ f.local_port }}
              </a>
              <Button variant="ghost" size="sm" class="h-5 px-1.5 text-[10px] text-destructive" @click="stopPortForward(f.id)">
                Stop
              </Button>
            </div>
          </div>
        </div>
      </div>

      <template #footer>
        <Button variant="outline" size="sm" @click="ws.connect(detailDesk.id)">Reconnect</Button>
        <Button
          variant="default"
          size="sm"
          @click="gridStore.addAgentPane(undefined, undefined, detailDesk.id); detailDeskId = null"
        >
          Spawn Pane
        </Button>
      </template>
    </AppModal>

    <div :class="['shrink-0 border-t border-border p-2', isCollapsed ? 'w-full flex justify-center' : '']">
      <Button
        variant="ghost"
        :size="isCollapsed ? 'icon' : 'sm'"
        @click="isCollapsed = !isCollapsed"
        :class="isCollapsed
          ? 'h-7 w-7 text-muted-foreground hover:text-foreground'
          : 'h-7 w-full justify-start gap-2 px-2 text-[11px] text-muted-foreground hover:text-foreground'"
        :title="isCollapsed ? 'Expand Sidebar' : 'Collapse Sidebar'"
      >
        <HugeiconsIcon :icon="PanelLeftCloseIcon" v-if="isCollapsed" class="w-4 h-4" />
        <HugeiconsIcon :icon="PanelLeftOpenIcon" v-else class="w-4 h-4" />
        <span v-if="!isCollapsed">Collapse sidebar</span>
      </Button>
    </div>
  </aside>
</template>
