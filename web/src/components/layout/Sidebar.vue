<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useSessionStore } from '../../stores/sessionStore'
import { useDeskStore, deskRoleMeta, inferDeskRole } from '../../stores/deskStore'
import type { DeskRole } from '../../types'
import { useGridStore } from '../../stores/gridStore'
import { useTunnelStore } from '../../stores/tunnelStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import { MAX_WORKSPACES } from '../../stores/sessionStore'
import { HugeiconsIcon } from '@hugeicons/vue'
import { FolderManagementIcon, Add01Icon, Delete02Icon, ArrowRight01Icon, PanelLeftCloseIcon, PanelLeftOpenIcon, LaptopAddIcon, ComputerActivityIcon } from '@hugeicons/core-free-icons'

const sessionStore = useSessionStore()
const deskStore = useDeskStore()
const gridStore = useGridStore()
const tunnelStore = useTunnelStore()
const ws = useWebSocket()

const showAddDeskModal = ref(false)
const detailDeskId = ref<string | null>(null)
const detailDesk = computed(() => (detailDeskId.value ? deskStore.getDesk(detailDeskId.value) : null))

const fwdRemotePort = ref<number>(3000)
const fwdLocalPort = ref<number>(3000)
const fwdError = ref('')
const detailGpuLabel = ref('')

async function refreshDetailGpu(deskId: string) {
  detailGpuLabel.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/gpu/info'))
    const data = await res.json()
    const devs = data?.gpu?.devices
    if (Array.isArray(devs) && devs.length > 0) {
      const d = devs[0]
      const vram = d.vram_total_mb > 0 ? ` · ${Math.round(d.vram_total_mb / 1024)} GB` : ''
      const util = typeof d.utilization_pct === 'number' ? ` · ${d.utilization_pct}%` : ''
      detailGpuLabel.value = `${d.name}${vram}${util}`
    }
  } catch {}
}

async function refreshPortForwards() {
  await tunnelStore.refreshForwards()
}

watch(detailDeskId, (id) => {
  fwdError.value = ''
  detailGpuLabel.value = ''
  if (id) {
    void refreshPortForwards()
    void refreshDetailGpu(id)
  }
})

const deskForwards = computed(() => {
  if (!detailDesk.value) return []
  return tunnelStore.forwardsForDesk(detailDesk.value.id)
})

async function startPortForward() {
  if (!detailDesk.value) return
  fwdError.value = ''
  try {
    await tunnelStore.startForward({
      deskId: detailDesk.value.id,
      remoteUrl: detailDesk.value.url,
      token: detailDesk.value.token,
      remotePort: Number(fwdRemotePort.value),
      localPort: Number(fwdLocalPort.value),
    })
  } catch (e: any) {
    fwdError.value = String(e)
  }
}

async function stopPortForward(id: string) {
  fwdError.value = ''
  try {
    await tunnelStore.stopForward(id)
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
const deskRole = ref<DeskRole>('dev')
const deskUrl = ref('')
const deskToken = ref('')
const deskError = ref('')

interface DiscoveredPeer {
  id: string
  name: string
  hostname: string
  os: string
  arch: string
  transport: string
  http_url: string
  ws_url: string
}
const discoveredPeers = ref<DiscoveredPeer[]>([])
const scanningPeers = ref(false)
const pairingPeerId = ref<string | null>(null)

interface SshHostEntry {
  host: string
  hostname?: string
  user?: string
  port?: number
  identity_file?: string
}
const sshHosts = ref<SshHostEntry[]>([])
const loadingSshHosts = ref(false)

async function loadSshHosts() {
  loadingSshHosts.value = true
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/ssh/hosts'))
    const data = await res.json()
    if (data?.ok && Array.isArray(data.hosts)) {
      sshHosts.value = data.hosts
    }
  } catch (_) {}
  finally {
    loadingSshHosts.value = false
  }
}

function openSshHost(host: string, upgradeToDesk: boolean) {
  const safeHost = host.trim()
  if (!safeHost) return
  const title = upgradeToDesk ? `Upgrade ${safeHost}` : `ssh ${safeHost}`
  const pane = gridStore.addShellPane(title, undefined, 'local')
  showAddDeskModal.value = false
  if (!pane) return
  const cmd = upgradeToDesk
    ? `ssh -t ${safeHost} "curl -fsSL https://raw.githubusercontent.com/nio-labs/nio-cm/main/install.sh | bash -s -- --cli && niocm --pair"`
    : `ssh ${safeHost}`
  setTimeout(() => {
    ws.sendCommand('pty_write', { sessionId: pane.sessionId, data: `${cmd}\r` }, 'local')
  }, 600)
}

async function scanDiscoverablePeers() {
  loadSshHosts()
  scanningPeers.value = true
  deskError.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/discovery/peers'))
    const data = await res.json()
    if (data?.ok && Array.isArray(data.peers)) {
      discoveredPeers.value = data.peers
    }
  } catch (_) {}
  finally {
    scanningPeers.value = false
  }
}

async function oneClickConnectPeer(peer: DiscoveredPeer) {
  pairingPeerId.value = peer.id
  deskError.value = ''
  try {
    const myName = deskStore.localDesk.hostname || 'NioCM Client'
    const myOs = deskStore.localDesk.os || 'web'
    const reqRes = await fetch(`${peer.http_url}/api/discovery/request`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ requester_name: myName, requester_os: myOs }),
    })
    const reqData = await reqRes.json()
    if (!reqData?.ok || !reqData.request_id) {
      deskError.value = reqData?.error || 'Target Desk declined discovery request.'
      pairingPeerId.value = null
      return
    }

    // Poll up to 60s for host Accept
    for (let i = 0; i < 40; i++) {
      await new Promise((r) => setTimeout(r, 1500))
      const pollRes = await fetch(`${peer.http_url}/api/discovery/request/${encodeURIComponent(reqData.request_id)}`)
      const pollData = await pollRes.json()
      if (pollData?.status === 'approved') {
        const added = deskStore.addDesk({
          name: peer.name || peer.hostname,
          url: peer.ws_url || pollData.ws_url,
          token: pollData.token || undefined,
          transport: peer.transport === 'tailscale' ? 'tailscale' : 'lan',
        })
        ws.connect(added.id)
        pairingPeerId.value = null
        showAddDeskModal.value = false
        return
      }
      if (pollData?.status === 'rejected') {
        deskError.value = `Connection rejected by ${peer.name}.`
        pairingPeerId.value = null
        return
      }
    }
    deskError.value = `Timed out waiting for Accept on ${peer.name}.`
  } catch (err: any) {
    deskError.value = err?.message || 'Unable to reach peer for 1-click pairing.'
  } finally {
    pairingPeerId.value = null
  }
}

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
    role: deskRole.value,
  })
  ws.connect(added.id)
  pairInput.value = ''
  deskName.value = ''
  deskAlias.value = ''
  deskRole.value = 'dev'
  deskUrl.value = ''
  deskToken.value = ''
  deskError.value = ''
  showAddDeskModal.value = false
}

function removeRemoteDesk(id: string) {
  ws.disconnect(id)
  deskStore.removeDesk(id)
}

interface SandboxItem {
  id: string
  name: string
  container_name: string
  image: string
  port: number
  ws_url: string
  token: string
  host_desk: string
}

const showSandboxModal = ref(false)
const sandboxHostDeskId = ref('local')
const sandboxName = ref('')
const sandboxImage = ref('ghcr.io/nio-labs/nio-cm:latest')
const sandboxMountCwd = ref('')
const sandboxReadOnly = ref(false)
const sandboxMemoryMb = ref(1024)
const sandboxCpus = ref(2)
const sandboxLoading = ref(false)
const sandboxError = ref('')
const activeSandboxes = ref<SandboxItem[]>([])

async function loadSandboxes() {
  sandboxError.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(sandboxHostDeskId.value, '/api/sandboxes'))
    const data = await res.json()
    if (data?.ok && Array.isArray(data.sandboxes)) {
      activeSandboxes.value = data.sandboxes
    }
  } catch {
    activeSandboxes.value = []
  }
}

function openSandboxModal() {
  const focused = gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
  sandboxMountCwd.value = focused?.cwd && focused.cwd !== '~' ? focused.cwd : ''
  sandboxError.value = ''
  showSandboxModal.value = true
  void loadSandboxes()
}

async function launchSandboxDesk() {
  sandboxLoading.value = true
  sandboxError.value = ''
  try {
    const isRemoteHost = sandboxHostDeskId.value !== 'local'
    const res = await fetch(deskStore.deskHttpUrl(sandboxHostDeskId.value, '/api/sandboxes'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name: sandboxName.value.trim() || null,
        image: sandboxImage.value.trim() || null,
        mount_cwd: sandboxMountCwd.value.trim() || null,
        read_only_mount: sandboxReadOnly.value,
        memory_mb: sandboxMemoryMb.value || null,
        cpus: sandboxCpus.value || null,
        expose_lan: isRemoteHost,
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok || !data?.sandbox) {
      throw new Error(data?.error || `HTTP ${res.status}`)
    }
    const sbx = data.sandbox as SandboxItem
    const added = deskStore.addDesk({
      name: sbx.name,
      url: sbx.ws_url,
      token: sbx.token,
      role: 'sandbox',
    })
    ws.connect(added.id)
    sandboxName.value = ''
    showSandboxModal.value = false
  } catch (err: any) {
    sandboxError.value = err?.message || 'Failed to launch sandbox'
  } finally {
    sandboxLoading.value = false
  }
}

async function destroySandbox(sbx: SandboxItem) {
  try {
    await fetch(
      deskStore.deskHttpUrl(sandboxHostDeskId.value, `/api/sandboxes/${encodeURIComponent(sbx.id)}`),
      { method: 'DELETE' }
    )
    const matchingDesk = deskStore.desks.find((d) => d.url === sbx.ws_url)
    if (matchingDesk && !matchingDesk.isLocal) {
      ws.disconnect(matchingDesk.id)
      deskStore.removeDesk(matchingDesk.id)
    }
    await loadSandboxes()
  } catch {}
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
          <div class="flex items-center gap-1">
            <Button
              variant="ghost"
              size="sm"
              @click.stop="openSandboxModal"
              class="h-5 px-1.5 rounded-full border border-border bg-muted/40 text-muted-foreground hover:text-foreground text-[10px]"
              title="Launch ephemeral Docker Sandbox Desk on any Desk"
            >
              Sandbox
            </Button>
            <Button
              variant="ghost"
              size="sm"
              @click.stop="showAddDeskModal = true; scanDiscoverablePeers()"
              class="h-5 px-1.5 rounded-full border border-border bg-muted/40 text-muted-foreground hover:text-foreground text-[10px] gap-0.5"
              title="Add remote Desk (Tailscale, Cloudflared, Railway, LAN)"
            >
              <HugeiconsIcon :icon="Add01Icon" class="w-2.5 h-2.5" />
              Add
            </Button>
          </div>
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
                <span
                  v-if="inferDeskRole(d) === 'prod' || inferDeskRole(d) === 'staging' || inferDeskRole(d) === 'sandbox'"
                  class="shrink-0 rounded border px-1 py-0.2 text-[8px] font-semibold"
                  :class="deskRoleMeta(inferDeskRole(d)).badgeClass"
                >
                  {{ deskRoleMeta(inferDeskRole(d)).shortLabel }}
                </span>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <span
                  v-if="ws.latencyMs(d.id).value !== null"
                  class="text-[9px] font-mono tabular-nums"
                  :class="(ws.latencyMs(d.id).value ?? 0) < 60 ? 'text-emerald-500' : (ws.latencyMs(d.id).value ?? 0) < 180 ? 'text-amber-500' : 'text-rose-500'"
                  title="WebSocket roundtrip latency"
                >
                  {{ ws.latencyMs(d.id).value }}ms
                </span>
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
          <div class="flex items-center justify-between">
            <label class="block font-medium text-foreground">Discoverable Desks (LAN &amp; Tailscale)</label>
            <Button variant="ghost" size="sm" class="h-6 text-[10px]" :disabled="scanningPeers" @click="scanDiscoverablePeers">
              {{ scanningPeers ? 'Scanning…' : 'Scan' }}
            </Button>
          </div>
          <div v-if="discoveredPeers.length" class="max-h-28 overflow-y-auto rounded-md border border-border bg-muted/20 p-1 space-y-1">
            <div
              v-for="peer in discoveredPeers"
              :key="peer.id"
              class="flex items-center justify-between gap-2 rounded px-2 py-1 text-[11px] hover:bg-muted/60"
            >
              <div class="min-w-0 flex-1">
                <div class="font-medium text-foreground truncate">{{ peer.name }}</div>
                <div class="text-[10px] text-muted-foreground font-mono truncate">{{ peer.transport }} · {{ peer.os }}</div>
              </div>
              <Button
                variant="default"
                size="sm"
                class="h-6 text-[10px] shrink-0"
                :disabled="pairingPeerId === peer.id"
                @click="oneClickConnectPeer(peer)"
              >
                {{ pairingPeerId === peer.id ? 'Waiting Accept…' : '1-Click Connect' }}
              </Button>
            </div>
          </div>
          <p v-else class="text-[10px] text-muted-foreground">
            {{ scanningPeers ? 'Searching LAN & Tailscale…' : 'No discoverable Desks found yet. Enable Auto-Discovery in Settings on the target machine.' }}
          </p>
        </div>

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

        <div v-if="sshHosts.length || loadingSshHosts" class="space-y-1.5">
          <div class="flex items-center justify-between">
            <label class="block font-medium text-foreground">~/.ssh/config Hosts</label>
            <span v-if="loadingSshHosts" class="text-[10px] text-muted-foreground">Reading...</span>
          </div>
          <div class="max-h-28 overflow-y-auto rounded-md border border-border bg-muted/20 p-1 space-y-1">
            <div
              v-for="h in sshHosts"
              :key="h.host"
              class="flex items-center justify-between gap-2 rounded px-2 py-1 text-[11px] hover:bg-muted/60"
            >
              <div class="min-w-0 flex-1">
                <div class="truncate font-medium text-foreground">{{ h.host }}</div>
                <div class="truncate text-[10px] text-muted-foreground font-mono">
                  {{ h.user ? `${h.user}@` : '' }}{{ h.hostname || h.host }}{{ h.port ? `:${h.port}` : '' }}
                </div>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  @click="openSshHost(h.host, false)"
                  class="rounded border border-border bg-background px-1.5 py-0.5 text-[10px] text-foreground hover:bg-muted"
                  title="Open raw SSH session in a local pane"
                >
                  Open SSH
                </button>
                <button
                  type="button"
                  @click="openSshHost(h.host, true)"
                  class="rounded bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary hover:bg-primary/25"
                  title="Install niocm CLI over SSH and print pairing info"
                >
                  Upgrade to Desk
                </button>
              </div>
            </div>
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
          <label class="block font-medium text-foreground">Role (border tint)</label>
          <select
            v-model="deskRole"
            class="w-full h-9 rounded-md border border-border bg-background px-2.5 text-xs outline-none focus:border-primary"
          >
            <option value="dev">Development (Blue)</option>
            <option value="staging">Staging (Amber)</option>
            <option value="prod">Production (Red)</option>
            <option value="sandbox">Sandbox (Purple)</option>
          </select>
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
      v-if="showSandboxModal"
      title="Launch Sandbox Desk"
      description="Spin up an ephemeral Docker NioCM container on any connected Desk."
      @close="showSandboxModal = false"
    >
      <template #icon><HugeiconsIcon :icon="LaptopAddIcon" class="w-4 h-4" /></template>
      <div class="space-y-3 text-xs">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <div class="space-y-1">
            <label class="block font-medium text-foreground">Host Desk (runs Docker)</label>
            <select
              v-model="sandboxHostDeskId"
              @change="loadSandboxes"
              class="w-full h-9 rounded-md border border-border bg-background px-2.5 text-xs outline-none focus:border-primary"
            >
              <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
                {{ d.isLocal && d.hostname ? `${d.hostname} (Local)` : d.name }}
              </option>
            </select>
          </div>
          <div class="space-y-1">
            <label class="block font-medium text-foreground">Sandbox Name (optional)</label>
            <input
              v-model="sandboxName"
              type="text"
              placeholder="e.g. Safe Agent Sandbox"
              class="w-full h-9 px-3 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
            />
          </div>
        </div>

        <div class="space-y-1">
          <label class="block font-medium text-foreground">Docker Image</label>
          <input
            v-model="sandboxImage"
            type="text"
            class="w-full h-9 px-3 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
          />
        </div>

        <div class="space-y-1">
          <label class="block font-medium text-foreground">Mount Workspace Folder on Host Desk (optional)</label>
          <input
            v-model="sandboxMountCwd"
            type="text"
            placeholder="/path/to/repo (mounted at /workspace)"
            class="w-full h-9 px-3 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
          />
        </div>

        <div class="flex flex-wrap items-center gap-4 text-[11px]">
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input v-model="sandboxReadOnly" type="checkbox" class="accent-primary" />
            <span>Read-only mount</span>
          </label>
          <label class="flex items-center gap-1.5">
            <span>RAM (MB)</span>
            <input v-model.number="sandboxMemoryMb" type="number" min="256" step="256" class="w-20 h-7 px-2 rounded border border-border bg-background font-mono" />
          </label>
          <label class="flex items-center gap-1.5">
            <span>CPUs</span>
            <input v-model.number="sandboxCpus" type="number" min="0.5" step="0.5" class="w-16 h-7 px-2 rounded border border-border bg-background font-mono" />
          </label>
        </div>

        <div v-if="sandboxError" class="text-[11px] text-destructive">{{ sandboxError }}</div>

        <div v-if="activeSandboxes.length > 0" class="pt-2 border-t border-border/60 space-y-1.5">
          <p class="text-[11px] font-medium text-muted-foreground">Active Sandboxes on Selected Desk</p>
          <div
            v-for="sbx in activeSandboxes"
            :key="sbx.id"
            class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/30 px-2.5 py-1.5"
          >
            <div class="min-w-0">
              <div class="font-medium text-foreground truncate">{{ sbx.name }}</div>
              <div class="text-[10px] font-mono text-muted-foreground truncate">{{ sbx.image }} · :{{ sbx.port }}</div>
            </div>
            <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive shrink-0" @click="destroySandbox(sbx)">
              Destroy
            </Button>
          </div>
        </div>
      </div>

      <template #footer>
        <Button variant="ghost" size="sm" @click="showSandboxModal = false">Cancel</Button>
        <Button variant="default" size="sm" :disabled="sandboxLoading" @click="launchSandboxDesk">
          {{ sandboxLoading ? 'Launching…' : 'Launch Sandbox' }}
        </Button>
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
            <span
              v-if="ws.latencyMs(detailDesk.id).value !== null"
              class="font-mono text-[10px]"
              :class="(ws.latencyMs(detailDesk.id).value ?? 0) < 60 ? 'text-emerald-500' : (ws.latencyMs(detailDesk.id).value ?? 0) < 180 ? 'text-amber-500' : 'text-rose-500'"
            >
              ({{ ws.latencyMs(detailDesk.id).value }}ms)
            </span>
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
        <div v-if="detailGpuLabel" class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">GPU</span>
          <span class="font-mono text-emerald-500 truncate max-w-[220px]" :title="detailGpuLabel">{{ detailGpuLabel }}</span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Transport</span>
          <span class="uppercase text-[10px] font-medium px-1.5 py-0.5 rounded bg-muted text-foreground">{{ detailDesk.transport }}</span>
        </div>
        <div class="flex items-center justify-between py-1.5 border-b border-border/50">
          <span class="text-muted-foreground">Role (border tint)</span>
          <select
            :value="inferDeskRole(detailDesk)"
            @change="deskStore.setDeskRole(detailDesk.id, ($event.target as HTMLSelectElement).value as DeskRole)"
            class="h-7 rounded border border-border bg-background px-2 text-[11px] outline-none focus:border-primary"
          >
            <option value="local">Local (Default)</option>
            <option value="dev">Development (Blue)</option>
            <option value="staging">Staging (Amber)</option>
            <option value="prod">Production (Red)</option>
            <option value="sandbox">Sandbox (Purple)</option>
          </select>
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
