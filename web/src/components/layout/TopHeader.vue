<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { renderSVG } from 'uqr'
import { useSessionStore } from '../../stores/sessionStore'
import { useGridStore, MAX_PANES } from '../../stores/gridStore'
import { useSettingsStore, type DeskOs } from '../../stores/settingsStore'
import { useDeskStore } from '../../stores/deskStore'
import { useQueueStore } from '../../stores/queueStore'
import { useTunnelStore } from '../../stores/tunnelStore'
import { useAlertStore } from '../../stores/alertStore'
import { usePipelineStore } from '../../stores/pipelineStore'
import { useAppsStore } from '../../stores/appsStore'
import { usePwa } from '../../composables/usePwa'
import { useKeybindings } from '../../composables/useKeybindings'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import AppModal from '../ui/AppModal.vue'
const DeskMemoryModal = defineAsyncComponent(() => import('../terminal/DeskMemoryModal.vue'))
const SharedStorageModal = defineAsyncComponent(() => import('../terminal/SharedStorageModal.vue'))
const DeskToolsModal = defineAsyncComponent(() => import('../terminal/DeskToolsModal.vue'))
const CommandPaletteModal = defineAsyncComponent(() => import('../terminal/CommandPaletteModal.vue'))
const DeskClipboardModal = defineAsyncComponent(() => import('../terminal/DeskClipboardModal.vue'))
const TaskQueueModal = defineAsyncComponent(() => import('../terminal/TaskQueueModal.vue'))
const TunnelManagerModal = defineAsyncComponent(() => import('../terminal/TunnelManagerModal.vue'))
const HandoffModal = defineAsyncComponent(() => import('../terminal/HandoffModal.vue'))
const LayoutProfilesModal = defineAsyncComponent(() => import('../terminal/LayoutProfilesModal.vue'))
const AlertRulesModal = defineAsyncComponent(() => import('../terminal/AlertRulesModal.vue'))
const PipelineRunnerModal = defineAsyncComponent(() => import('../terminal/PipelineRunnerModal.vue'))
const SnippetsContextModal = defineAsyncComponent(() => import('../terminal/SnippetsContextModal.vue'))
const QuickSearchModal = defineAsyncComponent(() => import('../terminal/QuickSearchModal.vue'))
const AssembleModal = defineAsyncComponent(() => import('../terminal/AssembleModal.vue'))
const BakeoffModal = defineAsyncComponent(() => import('../terminal/BakeoffModal.vue'))
const CheckpointsModal = defineAsyncComponent(() => import('../terminal/CheckpointsModal.vue'))
const VoicePromptModal = defineAsyncComponent(() => import('../terminal/VoicePromptModal.vue'))
const FleetRunnerModal = defineAsyncComponent(() => import('../terminal/FleetRunnerModal.vue'))
const AppsPickerModal = defineAsyncComponent(() => import('../terminal/AppsPickerModal.vue'))
const GlobalSearchModal = defineAsyncComponent(() => import('../terminal/GlobalSearchModal.vue'))
const GitPanelModal = defineAsyncComponent(() => import('../terminal/GitPanelModal.vue'))
const DeskInspectorModal = defineAsyncComponent(() => import('../terminal/DeskInspectorModal.vue'))
const ProjectLauncherModal = defineAsyncComponent(() => import('../terminal/ProjectLauncherModal.vue'))
const ShortcutsModal = defineAsyncComponent(() => import('../terminal/ShortcutsModal.vue'))
const OnboardingModal = defineAsyncComponent(() => import('../terminal/OnboardingModal.vue'))
import type { HandoffDraft } from '../terminal/HandoffModal.vue'
import { CpuChipIcon, PlusIcon, CommandLineIcon, Cog6ToothIcon, FolderOpenIcon, ClipboardDocumentListIcon, ArrowTopRightOnSquareIcon, MagnifyingGlassIcon } from '@heroicons/vue/24/outline'

const sessionStore = useSessionStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const deskStore = useDeskStore()
const queueStore = useQueueStore()
const tunnelStore = useTunnelStore()
const alertStore = useAlertStore()
const pipelineStore = usePipelineStore()
const appsStore = useAppsStore()
const { canInstall, isInstalled, needRefresh, installError, install, reviewUpdate } = usePwa()

const isEditingSession = ref(false)
const sessionNameInput = ref('')
const sessionInput = ref<HTMLInputElement | null>(null)
const showSettingsModal = ref(false)
const showMemoryModal = ref(false)
const showStorageModal = ref(false)
const showClipboardModal = ref(false)
const showQueueModal = ref(false)
const showTunnelModal = ref(false)
const showHandoffModal = ref(false)
const showProfilesModal = ref(false)
const showAlertsModal = ref(false)
const showPipelinesModal = ref(false)
const showAssembleModal = ref(false)
const assembleInitialGoal = ref('')
const assembleInitialCwd = ref('')
const showBakeoffModal = ref(false)
const showCheckpointsModal = ref(false)
const showVoiceModal = ref(false)
const showFleetModal = ref(false)
const showAppsModal = ref(false)
const showGlobalSearchModal = ref(false)
const showGitPanelModal = ref(false)
const showInspectorModal = ref(false)
const showLauncherModal = ref(false)
const showShortcutsModal = ref(false)
const showOnboardingModal = ref(false)
const showToolsMenu = ref(false)
const showLayoutMenu = ref(false)
const { matches: matchesKeybinding } = useKeybindings()

function toggleFileExplorer() {
  window.dispatchEvent(new CustomEvent('nio:toggle-files'))
}

function toggleMacroBar() {
  window.dispatchEvent(new CustomEvent('nio:toggle-macros'))
}
const appsInitialDeskId = ref('')
const appsInitialQuery = ref('')
const appAllowlistInput = ref('')
const appConfigStatus = ref('')
const handoffDraft = ref<HandoffDraft | null>(null)
const showToolsModal = ref(false)
const toolsInitialTab = ref<'worktrees' | 'vault' | 'cron'>('worktrees')
const showSnippetsModal = ref(false)
const snippetsInitialTab = ref<'snippets' | 'context'>('snippets')
function openSnippets(tab: 'snippets' | 'context') {
  snippetsInitialTab.value = tab
  showSettingsModal.value = false
  showSnippetsModal.value = true
}
const showCommandPalette = ref(false)
const showQuickSearch = ref(false)
const quickSearchMode = ref<'files' | 'history'>('files')

function openQuickSearch(mode: 'files' | 'history') {
  quickSearchMode.value = mode
  showCommandPalette.value = false
  showQuickSearch.value = true
}

function handleQuickOpenFile(path: string, deskId: string) {
  showQuickSearch.value = false
  window.dispatchEvent(new CustomEvent('nio:open-file', { detail: { path, deskId } }))
}

function openTools(tab: 'worktrees' | 'vault' | 'cron') {
  toolsInitialTab.value = tab
  showSettingsModal.value = false
  showToolsModal.value = true
}
const settingsTab = ref<'agent' | 'appearance' | 'terminal' | 'sharing' | 'gpu' | 'sync'>('agent')

const gpuLoading = ref(false)
const gpuDevices = ref<Array<{ name: string; vendor: string; vram_total_mb: number; vram_free_mb: number; utilization_pct?: number; temperature_c?: number }>>([])
const gpuBackend = ref('none')
const gpuConfig = ref({
  enabled: false,
  is_hub: false,
  hub_desk_id: 'local',
  ollama_url: 'http://127.0.0.1:11434',
  openai_base_url: '',
})
const gpuSaveStatus = ref('')

async function loadGpuHub() {
  gpuLoading.value = true
  gpuSaveStatus.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/gpu/hub'))
    const data = await res.json()
    if (data?.ok) {
      if (data.gpu) {
        gpuDevices.value = Array.isArray(data.gpu.devices) ? data.gpu.devices : []
        gpuBackend.value = data.gpu.backend || 'none'
      }
      if (data.config) {
        gpuConfig.value = { ...gpuConfig.value, ...data.config }
      }
    }
  } catch {
  } finally {
    gpuLoading.value = false
  }
}

async function saveGpuConfig() {
  gpuSaveStatus.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/gpu/config'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(gpuConfig.value),
    })
    const data = await res.json()
    if (data?.ok) {
      gpuSaveStatus.value = 'Saved Shared GPU config.'
    }
  } catch {
    gpuSaveStatus.value = 'Failed to save GPU config.'
  }
}

function handlePaletteShortcut(ev: KeyboardEvent) {
  if (matchesKeybinding('shortcuts', ev) || ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.key === '/')) {
    ev.preventDefault()
    showShortcutsModal.value = !showShortcutsModal.value
    return
  }
  if (matchesKeybinding('global_search', ev)) {
    ev.preventDefault()
    showGlobalSearchModal.value = !showGlobalSearchModal.value
    return
  }
  if (matchesKeybinding('cmd_palette', ev)) {
    ev.preventDefault()
    showCommandPalette.value = !showCommandPalette.value
    return
  }
  if (matchesKeybinding('quick_files', ev)) {
    ev.preventDefault()
    openQuickSearch('files')
    return
  }
  if (matchesKeybinding('quick_history', ev)) {
    ev.preventDefault()
    openQuickSearch('history')
    return
  }
  if (!(ev.ctrlKey || ev.metaKey) || ev.altKey) return
  const key = ev.key.toLowerCase()
  if (ev.shiftKey) {
    if (key === 'f') {
      ev.preventDefault()
      showGlobalSearchModal.value = !showGlobalSearchModal.value
    }
    return
  }
  if (key === 'k') {
    ev.preventDefault()
    showCommandPalette.value = !showCommandPalette.value
  } else if (key === 'p') {
    ev.preventDefault()
    openQuickSearch('files')
  } else if (key === 'h') {
    ev.preventDefault()
    openQuickSearch('history')
  } else if (ev.code === 'Space') {
    ev.preventDefault()
    showVoiceModal.value = !showVoiceModal.value
  }
}

function handleOpenHandoffEvent(e: Event) {
  const detail = (e as CustomEvent<HandoffDraft>).detail
  handoffDraft.value = detail ?? null
  showHandoffModal.value = true
}

function handleOpenAssembleEvent(e: Event) {
  const detail = (e as CustomEvent<{ goal?: string; cwd?: string }>).detail
  assembleInitialGoal.value = detail?.goal || ''
  assembleInitialCwd.value = detail?.cwd || ''
  showFleetModal.value = false
  showAssembleModal.value = true
}

onMounted(() => {
  window.addEventListener('keydown', handlePaletteShortcut)
  window.addEventListener('nio:open-handoff', handleOpenHandoffEvent)
  window.addEventListener('nio:open-assemble', handleOpenAssembleEvent)
})

onUnmounted(() => {
  window.removeEventListener('keydown', handlePaletteShortcut)
  window.removeEventListener('nio:open-handoff', handleOpenHandoffEvent)
  window.removeEventListener('nio:open-assemble', handleOpenAssembleEvent)
})

const deskDiscoverable = ref(false)
const deskDisplayName = ref('')

async function loadDiscoveryConfig() {
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/discovery/config'))
    const data = await res.json()
    if (data?.ok && data.config) {
      deskDiscoverable.value = Boolean(data.config.discoverable)
      deskDisplayName.value = data.config.display_name || ''
    }
  } catch (_) {}
  await appsStore.loadConfig('local')
  appAllowlistInput.value = appsStore.config.allowed_apps.join(', ')
}

async function saveAppStreamPolicy() {
  appConfigStatus.value = ''
  const allowed_apps = appAllowlistInput.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
  const ok = await appsStore.saveConfig({
    ...appsStore.config,
    allowed_apps,
  })
  appConfigStatus.value = ok ? 'Saved app sharing policy.' : appsStore.error || 'Save failed'
}

function handleOpenApps(payload?: { deskId?: string; query?: string }) {
  appsInitialDeskId.value = payload?.deskId || 'local'
  appsInitialQuery.value = payload?.query || ''
  showAppsModal.value = true
}

async function toggleDeskDiscoverable(enabled: boolean) {
  deskDiscoverable.value = enabled
  try {
    await fetch(deskStore.deskHttpUrl('local', '/api/discovery/config'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        discoverable: enabled,
        display_name: deskDisplayName.value,
      }),
    })
  } catch (_) {}
}

async function toggleSyncDeskMemory(enabled: boolean) {
  settingsStore.setSyncDeskMemory(enabled)
  try {
    const url = deskStore.deskHttpUrl('local', '/api/memory/config')
    await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sync_enabled: enabled }),
    })
  } catch (_) {}
}
const syncJsonInput = ref('')
const syncStatus = ref('')
const syncError = ref('')

const activeThemeSwatches = computed(() => {
  const p = settingsStore.getActiveTerminalPalette()
  return [p.background, p.foreground, p.cursor, p.green, p.blue, p.magenta].filter(Boolean) as string[]
})

const osLabels: { os: DeskOs; label: string }[] = [
  { os: 'windows', label: 'Windows' },
  { os: 'macos', label: 'macOS' },
  { os: 'linux', label: 'Linux' },
]

function copyConfigJson() {
  const raw = settingsStore.exportConfigJson()
  navigator.clipboard.writeText(raw).then(() => {
    syncError.value = ''
    syncStatus.value = 'Copied config JSON to clipboard'
  }).catch(() => {
    syncJsonInput.value = raw
    syncStatus.value = 'Config JSON loaded below'
  })
}

function downloadConfigJson() {
  const raw = settingsStore.exportConfigJson()
  const blob = new Blob([raw], { type: 'application/json' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = 'niocm-config.json'
  a.click()
  URL.revokeObjectURL(url)
  syncError.value = ''
  syncStatus.value = 'Downloaded niocm-config.json'
}

function applyImportedConfig() {
  syncError.value = ''
  syncStatus.value = ''
  try {
    settingsStore.importConfigJson(syncJsonInput.value)
    syncStatus.value = 'Imported settings & desks. Refresh if desks changed.'
    syncJsonInput.value = ''
  } catch (e: any) {
    syncError.value = `Invalid JSON: ${e?.message || e}`
  }
}

async function startEdit() {
  sessionNameInput.value = sessionStore.activeSession.name
  isEditingSession.value = true
  await nextTick()
  sessionInput.value?.focus()
  sessionInput.value?.select()
}

interface DiagnosticCheck {
  name: string
  status: 'ok' | 'warn' | 'error'
  detail: string
}

interface DiagnosticsReport {
  ok: boolean
  version: string
  os: string
  arch: string
  checks: DiagnosticCheck[]
}

const diagnosticsLoading = ref(false)
const diagnosticsError = ref('')
const diagnosticsReport = ref<DiagnosticsReport | null>(null)

const qrPairUrl = ref('')
const qrPairSvg = ref('')
const qrPairTailscale = ref(false)
const qrPairTokenIncluded = ref(false)
const qrPairLoading = ref(false)
const qrPairCopied = ref(false)

async function loadMobilePairQr() {
  qrPairLoading.value = true
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/desk/pair'))
    const data = await res.json()
    const url = data?.ok && data?.url ? String(data.url) : window.location.href
    qrPairUrl.value = url
    qrPairTailscale.value = Boolean(data?.tailscale)
    qrPairTokenIncluded.value = Boolean(data?.token_included)
    qrPairSvg.value = renderSVG(url, { ecc: 'M', border: 2 })
  } catch {
    const fallback = window.location.href
    qrPairUrl.value = fallback
    qrPairSvg.value = renderSVG(fallback, { ecc: 'M', border: 2 })
  } finally {
    qrPairLoading.value = false
  }
}

async function copyMobilePairUrl() {
  if (!qrPairUrl.value) return
  try {
    await navigator.clipboard.writeText(qrPairUrl.value)
    qrPairCopied.value = true
    setTimeout(() => {
      qrPairCopied.value = false
    }, 1500)
  } catch {}
}

async function runDiagnostics() {
  diagnosticsLoading.value = true
  diagnosticsError.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/diagnostics'))
    const data = await res.json()
    if (!res.ok || !data?.ok || !data?.report) {
      throw new Error(data?.error || `HTTP ${res.status}`)
    }
    diagnosticsReport.value = data.report as DiagnosticsReport
  } catch (err: any) {
    diagnosticsError.value = err?.message || 'Failed to run diagnostics'
  } finally {
    diagnosticsLoading.value = false
  }
}

function saveEdit() {
  if (sessionNameInput.value.trim()) {
    sessionStore.renameSession(sessionStore.activeSessionId, sessionNameInput.value.trim())
  }
  isEditingSession.value = false
}
</script>

<template>
  <header class="app-toolbar h-11 border-b border-border bg-card/80 backdrop-blur px-2 flex items-center justify-between select-none shrink-0 z-30">
    <!-- Left: Branding & Session info -->
    <div class="flex items-center gap-3">
      <div class="flex items-center gap-2 tracking-tight text-sm">
        <div class="h-6 w-6 rounded-sm overflow-hidden flex items-center justify-center shadow-xs shrink-0">
          <svg viewBox="0 0 2042 2042" class="w-full h-full" fill="none" xmlns="http://www.w3.org/2000/svg" style="color-scheme: light dark;">
            <rect width="2042" height="2042" rx="300" fill="#008080" style="fill: #008080 !important;" />
            <path d="M570 710L980 1021L570 1332" stroke="white" stroke-width="150" stroke-linecap="round" stroke-linejoin="round"/>
            <circle cx="1330" cy="1235" r="130" fill="white"/>
          </svg>
        </div>
        <span class="text-foreground font-normal text-sm tracking-tight">
          NioCM
        </span>
        <Badge variant="outline" class="hidden sm:inline-flex text-[9px] px-1.5 py-0 h-4 border-border font-normal bg-muted/40 text-muted-foreground whitespace-nowrap">
          Agentic Terminal
        </Badge>
      </div>

      <div class="hidden sm:block h-4 w-px bg-border mx-1"></div>

      <!-- Current Session Name -->
      <div class="workspace-name hidden sm:flex items-center gap-1.5 text-xs whitespace-nowrap">
        <FolderOpenIcon class="w-3.5 h-3.5 text-muted-foreground" />
        <template v-if="!isEditingSession">
          <span 
            @dblclick="startEdit"
            title="Double-click to rename session"
            class="font-normal text-foreground hover:text-primary transition-colors cursor-pointer px-1.5 py-0.5 rounded hover:bg-muted/60"
          >
            {{ sessionStore.activeSession.name }}
          </span>
        </template>
        <template v-else>
          <input
            ref="sessionInput"
            v-model="sessionNameInput"
            @blur="saveEdit"
            @keyup.enter="saveEdit"
            class="h-6 px-1.5 bg-background border border-primary rounded text-xs outline-none w-36"
          />
        </template>
      </div>
    </div>

    <!-- Right: Actions & Settings -->
    <div class="flex items-center gap-1.5">
      <!-- Add Default AI Agent -->
      <Button 
        variant="default" 
        size="sm" 
        @click="gridStore.addAgentPane()"
        :disabled="gridStore.activePanes.length >= MAX_PANES"
        :title="`Spawn ${settingsStore.activeAgentLabel} Agent Pane (Alt+N)`"
        class="h-7 px-2 sm:px-2.5 text-xs gap-1 font-normal whitespace-nowrap shrink-0"
      >
        <CpuChipIcon class="w-3.5 h-3.5" />
        <span>+ {{ settingsStore.activeAgentLabel }}</span>
      </Button>

      <!-- Add Regular Shell -->
      <Button 
        variant="outline" 
        size="sm" 
        @click="gridStore.addShellPane()"
        :disabled="gridStore.activePanes.length >= MAX_PANES"
        title="Spawn Shell Pane (Alt+Shift+N)"
        class="h-7 px-2 sm:px-2.5 text-xs gap-1 font-normal whitespace-nowrap shrink-0"
      >
        <PlusIcon class="w-3.5 h-3.5" />
        <span class="hidden sm:inline">Shell</span>
      </Button>


      <!-- Command Palette Pill -->
      <Button
        variant="outline"
        size="sm"
        @click="showCommandPalette = !showCommandPalette"
        title="Command Palette & @desk Router (Ctrl+K)"
        class="h-7 px-2.5 gap-2 text-[11px] font-normal text-muted-foreground hover:text-foreground hidden md:inline-flex whitespace-nowrap"
      >
        <MagnifyingGlassIcon class="w-3 h-3 opacity-70" />
        <span>Command Palette</span>
        <kbd class="px-1.5 py-0.5 rounded bg-muted text-[9px] font-mono text-muted-foreground">Ctrl+K</kbd>
      </Button>

      <!-- Layout Presets Dropdown -->
      <div class="relative shrink-0 hidden sm:block">
        <Button
          :variant="showLayoutMenu ? 'secondary' : 'ghost'"
          size="sm"
          @click.stop="showLayoutMenu = !showLayoutMenu; showToolsMenu = false"
          title="Workspace Layout Presets"
          class="h-7 px-2 gap-1 text-[11px] text-muted-foreground hover:text-foreground"
        >
          <span>Layout</span>
          <span class="text-[9px] opacity-70">▾</span>
        </Button>
        <div v-if="showLayoutMenu" class="fixed inset-0 z-40" @click="showLayoutMenu = false"></div>
        <div
          v-if="showLayoutMenu"
          class="absolute right-0 top-full z-50 mt-1.5 w-44 rounded-xl border border-border bg-card p-1.5 shadow-2xl space-y-0.5 text-[11px]"
          @click.stop
        >
          <button
            v-for="preset in (['1x1', '1+1', '1+2', '2x2', '3-col'] as const)"
            :key="preset"
            type="button"
            class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted font-mono"
            @click="showLayoutMenu = false; gridStore.applyQuickPreset(preset)"
          >
            <span>{{ preset }}</span>
            <span class="text-[10px] font-sans text-muted-foreground">Preset</span>
          </button>
          <div class="my-1 border-t border-border/60"></div>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showLayoutMenu = false; showProfilesModal = true">
            <span>Saved Profiles</span><span class="text-[10px] text-muted-foreground">Manage</span>
          </button>
        </div>
      </div>

      <!-- Tools Dropdown -->
      <div class="relative shrink-0">
        <Button
          :variant="showToolsMenu ? 'secondary' : 'ghost'"
          size="sm"
          @click.stop="showToolsMenu = !showToolsMenu; showLayoutMenu = false"
          title="More Workspace & Agent Tools"
          class="h-7 px-2 gap-1 text-[11px] text-muted-foreground hover:text-foreground"
        >
          <span>Tools</span>
          <span v-if="tunnelStore.activeCount > 0 || queueStore.queuedCount > 0 || gridStore.broadcastPaneIds.length > 0" class="h-1.5 w-1.5 rounded-full bg-primary"></span>
          <span class="text-[9px] opacity-70">▾</span>
        </Button>

        <div
          v-if="showToolsMenu"
          class="fixed inset-0 z-40"
          @click="showToolsMenu = false"
        ></div>
        <div
          v-if="showToolsMenu"
          class="absolute right-0 top-full z-50 mt-1.5 w-60 max-h-[75dvh] overflow-y-auto rounded-xl border border-border bg-card p-1.5 shadow-2xl space-y-0.5 text-[11px]"
          @click.stop
        >
          <div class="px-2.5 py-1 text-[9px] font-semibold uppercase tracking-wider text-muted-foreground">Workspace &amp; Git</div>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; toggleFileExplorer()">
            <span>Workspace Files</span><span class="text-[10px] text-muted-foreground">Explorer</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showGlobalSearchModal = true">
            <span>Global Code Search</span><span class="text-[10px] text-muted-foreground">Ctrl+Shift+F</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showGitPanelModal = true">
            <span>Git Stage &amp; Diff</span><span class="text-[10px] text-muted-foreground">Branches</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showLauncherModal = true">
            <span>Scripts &amp; Compose</span><span class="text-[10px] text-muted-foreground">Launch</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showInspectorModal = true">
            <span>Process, Port &amp; Logs</span><span class="text-[10px] text-muted-foreground">Inspect</span>
          </button>
          <div class="my-1 border-t border-border/60"></div>
          <div class="px-2.5 py-1 text-[9px] font-semibold uppercase tracking-wider text-muted-foreground">Agents &amp; Multi-Desk</div>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showAssembleModal = true">
            <span>Nio Assemble</span><span class="text-[10px] text-primary">Orchestrate</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showFleetModal = true">
            <span>Distributed Fleet Runner</span><span class="text-[10px] text-muted-foreground">Matrix</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showBakeoffModal = true">
            <span>Agent Bake-Off</span><span class="text-[10px] text-muted-foreground">2-Up</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; gridStore.toggleBroadcastAll()">
            <span>Broadcast Input</span><span class="text-[10px]" :class="gridStore.broadcastPaneIds.length ? 'text-amber-500 font-semibold' : 'text-muted-foreground'">{{ gridStore.broadcastPaneIds.length ? `ON (${gridStore.broadcastPaneIds.length})` : 'Off' }}</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; toggleMacroBar()">
            <span>Pinned Quick-Macro Bar</span><span class="text-[10px] text-muted-foreground">Toggle</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showCheckpointsModal = true">
            <span>Instant Checkpoints</span><span class="text-[10px] text-muted-foreground">Rollback</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showQueueModal = true">
            <span>Prompt Queue</span><span class="text-[10px] text-muted-foreground">{{ queueStore.queuedCount }}</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showPipelinesModal = true">
            <span>Agentic Pipelines</span><span class="text-[10px] text-muted-foreground">{{ pipelineStore.isRunning ? 'Running' : 'Chain' }}</span>
          </button>
          <div class="my-1 border-t border-border/60"></div>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showTunnelModal = true">
            <span>Tunnel Manager</span><span class="text-[10px] text-muted-foreground">{{ tunnelStore.activeCount }}</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showClipboardModal = true">
            <span>Cross-Desk Clipboard</span><span class="text-[10px] text-muted-foreground">Sync</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showAlertsModal = true">
            <span>Alert Rules &amp; Webhooks</span><span class="text-[10px] text-muted-foreground">{{ alertStore.isAnyAlertEnabled ? 'On' : 'Off' }}</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showVoiceModal = true">
            <span>Push-to-Talk Prompt</span><span class="text-[10px] text-muted-foreground">Ctrl+Space</span>
          </button>
          <button type="button" class="flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-left hover:bg-muted" @click="showToolsMenu = false; showOnboardingModal = true">
            <span>Quick-Start &amp; Readiness</span><span class="text-[10px] text-primary">Wizard</span>
          </button>
        </div>
      </div>

      <!-- Keyboard Shortcuts -->
      <Button
        variant="ghost"
        size="icon"
        @click="showShortcutsModal = true"
        title="Keyboard Shortcuts & Keybindings (Ctrl+/)"
        class="h-7 w-7 text-xs font-mono text-muted-foreground hover:text-foreground shrink-0"
      >
        ?
      </Button>

      <!-- Settings Dialog Button -->
      <Button
        variant="ghost"
        size="icon"
        @click="showSettingsModal = !showSettingsModal; if (showSettingsModal) { loadDiscoveryConfig(); loadGpuHub() }"
        title="NioCM Settings"
        class="h-7 w-7 text-muted-foreground hover:text-foreground shrink-0"
      >
        <Cog6ToothIcon class="w-3.5 h-3.5" />
      </Button>

    </div>

    <AppModal v-if="showSettingsModal" title="Settings" description="Make your workspace feel right." @close="showSettingsModal = false">
      <template #icon><Cog6ToothIcon class="w-4 h-4" /></template>
          <div class="space-y-4">
            <!-- Tabs -->
            <div class="flex flex-nowrap items-center gap-1 overflow-x-auto rounded-lg bg-muted/60 p-1 text-[11px] no-scrollbar">
              <button
                v-for="tab in [
                  { id: 'agent', label: 'Agent & Shell' },
                  { id: 'appearance', label: 'Appearance' },
                  { id: 'terminal', label: 'Terminal' },
                  { id: 'sharing', label: 'Memory & Storage' },
                  { id: 'gpu', label: 'Shared GPU' },
                  { id: 'sync', label: 'Sync' },
                ]"
                :key="tab.id"
                type="button"
                @click="settingsTab = tab.id as any"
                :class="[
                  'shrink-0 whitespace-nowrap rounded-md px-2.5 py-1.5 font-medium transition-colors',
                  settingsTab === tab.id ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'
                ]"
              >
                {{ tab.label }}
              </button>
            </div>

            <!-- Tab 1: Agent & Shell -->
            <div v-if="settingsTab === 'agent'" class="space-y-4">
              <div class="space-y-2">
                <label class="block font-medium text-foreground">Default AI agent</label>
                <select
                  :value="settingsStore.defaultAgent"
                  @change="settingsStore.setDefaultAgent(($event.target as HTMLSelectElement).value)"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                >
                  <option
                    v-for="a in settingsStore.availableAgents"
                    :key="a.id"
                    :value="a.id"
                  >
                    {{ a.label }}
                  </option>
                </select>
                <input
                  v-if="settingsStore.defaultAgent === 'custom'"
                  type="text"
                  placeholder="CLI command (e.g. aider, goose, gemini)"
                  :value="settingsStore.customAgentCommand"
                  @input="settingsStore.setCustomAgentCommand(($event.target as HTMLInputElement).value)"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                />
              </div>

              <div class="space-y-2.5 rounded-lg border border-border/60 bg-muted/40 p-3.5">
                <div class="flex items-center justify-between">
                  <span class="font-medium text-foreground">Default shell by OS</span>
                  <span v-if="deskStore.localDesk.os" class="text-[10px] font-mono text-muted-foreground">
                    Local: {{ deskStore.localDesk.os }}
                  </span>
                </div>
                <div v-for="item in osLabels" :key="item.os" class="flex items-center justify-between gap-3">
                  <label class="text-[11px] text-muted-foreground w-16 shrink-0">{{ item.label }}</label>
                  <select
                    :value="settingsStore.defaultShellByOs[item.os]"
                    @change="settingsStore.setDefaultShellForOs(item.os, ($event.target as HTMLSelectElement).value)"
                    class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary"
                  >
                    <option
                      v-for="opt in settingsStore.shellOptionsByOs[item.os]"
                      :key="opt.value"
                      :value="opt.value"
                    >
                      {{ opt.label }}
                    </option>
                  </select>
                </div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2">
                <p class="font-medium text-foreground">Desktop app</p>
                <p v-if="isInstalled" class="text-muted-foreground">NioCM is installed.</p>
                <template v-else>
                  <p class="text-muted-foreground">Install NioCM for its own app window and quick access from your device.</p>
                  <Button v-if="canInstall" size="sm" @click="install">Install NioCM</Button>
                  <p v-else class="text-[11px] text-muted-foreground">Use your browser’s Install app option, or Share → Add to Home Screen on iPhone and iPad.</p>
                </template>
                <p v-if="installError" role="alert" class="text-destructive">{{ installError }}</p>
                <Button v-if="needRefresh" variant="outline" size="sm" @click="showSettingsModal = false; reviewUpdate()">Review available update</Button>
              </div>
            </div>

            <!-- Tab 2: Appearance -->
            <div v-else-if="settingsTab === 'appearance'" class="space-y-4">
              <div class="space-y-2">
                <div class="flex items-center justify-between">
                  <label class="font-medium text-foreground">Terminal theme</label>
                  <div class="flex items-center gap-1" title="Active theme palette">
                    <span
                      v-for="(hex, idx) in activeThemeSwatches"
                      :key="idx"
                      class="w-3 h-3 rounded-full border border-border/80"
                      :style="{ backgroundColor: hex }"
                    ></span>
                  </div>
                </div>
                <select
                  :value="settingsStore.terminalTheme"
                  @change="settingsStore.setTerminalTheme(($event.target as HTMLSelectElement).value)"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                >
                  <option 
                    v-for="t in settingsStore.availableTerminalThemes" 
                    :key="t.value" 
                    :value="t.value"
                  >
                    {{ t.label }}
                  </option>
                </select>
              </div>

              <div class="space-y-2">
                <label class="block font-medium text-foreground">Font family</label>
                <select
                  :value="settingsStore.fontFamily"
                  @change="settingsStore.setFontFamily(($event.target as HTMLSelectElement).value)"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                >
                  <option 
                    v-for="f in settingsStore.availableFontFamilies" 
                    :key="f.value" 
                    :value="f.value"
                  >
                    {{ f.label }}
                  </option>
                </select>
              </div>

              <div class="space-y-2">
                <div class="flex items-center justify-between">
                  <label class="font-medium text-foreground">Interface scale</label>
                  <span class="text-[11px] tabular-nums text-muted-foreground">{{ Math.round(settingsStore.uiScale * 100) }}%</span>
                </div>
                <input 
                  type="range" 
                  min="0.75" 
                  max="1.5" 
                  step="0.05"
                  :value="settingsStore.uiScale"
                  @input="settingsStore.setUiScale(parseFloat(($event.target as HTMLInputElement).value))"
                  class="w-full accent-primary cursor-pointer"
                />
              </div>
            </div>

            <!-- Tab 3: Terminal -->
            <div v-else-if="settingsTab === 'terminal'" class="space-y-4">
              <div class="space-y-2">
                <label class="block font-medium text-foreground">Terminal font size (px)</label>
                <input 
                  type="number" 
                  min="8" 
                  max="32" 
                  step="0.5"
                  :value="settingsStore.terminalFontSize"
                  @input="settingsStore.setTerminalFontSize(parseFloat(($event.target as HTMLInputElement).value))"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                />
              </div>

              <div class="space-y-2">
                <label class="block font-medium text-foreground">Cursor style</label>
                <select
                  :value="settingsStore.cursorStyle"
                  @change="settingsStore.setCursorStyle(($event.target as HTMLSelectElement).value as 'block' | 'underline' | 'bar')"
                  class="w-full h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 transition-colors"
                >
                  <option value="block">Block</option>
                  <option value="underline">Underline</option>
                  <option value="bar">Bar</option>
                </select>
              </div>

              <div class="space-y-3 rounded-lg border border-border/60 bg-muted/40 p-3.5">
                <label class="flex items-center gap-2 cursor-pointer">
                  <input 
                    type="checkbox" 
                    :checked="settingsStore.cursorBlink"
                    @change="settingsStore.setCursorBlink(($event.target as HTMLInputElement).checked)"
                    class="h-3.5 w-3.5 rounded border-border bg-background accent-primary"
                  />
                  <span class="block font-medium text-foreground">Blink cursor</span>
                </label>

                <label class="flex items-center gap-2 cursor-pointer">
                  <input 
                    type="checkbox" 
                    :checked="settingsStore.copyOnSelect"
                    @change="settingsStore.setCopyOnSelect(($event.target as HTMLInputElement).checked)"
                    class="h-3.5 w-3.5 rounded border-border bg-background accent-primary"
                  />
                  <span class="block font-medium text-foreground">Copy on select</span>
                </label>
              </div>
            </div>

            <!-- Tab 4: Memory & Storage -->
            <div v-else-if="settingsTab === 'sharing'" class="space-y-4">
              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Auto-Discovery (LAN &amp; Tailscale)</p>
                    <p class="text-[11px] text-muted-foreground">Let nearby NioCM Desks find this machine for 1-click pairing (requires your Accept).</p>
                  </div>
                  <input
                    type="checkbox"
                    :checked="deskDiscoverable"
                    @change="toggleDeskDiscoverable(($event.target as HTMLInputElement).checked)"
                    class="h-4 w-4 rounded border-border bg-background accent-primary shrink-0"
                  />
                </div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Sync Desk Memory to NioDB</p>
                    <p class="text-[11px] text-muted-foreground">Opt-in (off by default). Saves structured task summaries &amp; decisions for cross-Desk Dolphin recall.</p>
                  </div>
                  <input
                    type="checkbox"
                    :checked="settingsStore.syncDeskMemory"
                    @change="toggleSyncDeskMemory(($event.target as HTMLInputElement).checked)"
                    class="h-4 w-4 rounded border-border bg-background accent-primary shrink-0"
                  />
                </div>
                <Button variant="outline" size="sm" @click="showSettingsModal = false; showMemoryModal = true">Open Desk Memory Recall</Button>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Share Desk Apps (App Streaming Policy)</p>
                    <p class="text-[11px] text-muted-foreground">Allow authorized remote Desks to list, launch, or control GUI windows on this machine (disabled by default).</p>
                  </div>
                  <Button variant="outline" size="sm" @click="showSettingsModal = false; handleOpenApps()">Open Apps</Button>
                </div>
                <div class="flex flex-wrap gap-4 text-[11px]">
                  <label class="flex items-center gap-1.5 cursor-pointer">
                    <input v-model="appsStore.config.enabled" type="checkbox" class="accent-primary" @change="saveAppStreamPolicy" />
                    <span>Enable App Sharing</span>
                  </label>
                  <label class="flex items-center gap-1.5 cursor-pointer">
                    <input v-model="appsStore.config.allow_launch" type="checkbox" class="accent-primary" @change="saveAppStreamPolicy" />
                    <span>Allow App Launch</span>
                  </label>
                  <label class="flex items-center gap-1.5 cursor-pointer">
                    <input v-model="appsStore.config.allow_input" type="checkbox" class="accent-primary" @change="saveAppStreamPolicy" />
                    <span>Allow Input Control</span>
                  </label>
                  <label class="flex items-center gap-1.5 cursor-pointer">
                    <input v-model="appsStore.config.ghost_display" type="checkbox" class="accent-primary" @change="saveAppStreamPolicy" />
                    <span>Ghost Display (Xvfb / Off-screen)</span>
                  </label>
                </div>
                <div class="flex items-center gap-2">
                  <input
                    v-model="appAllowlistInput"
                    type="text"
                    placeholder="Optional allowlist (e.g. code, chrome, xcode) — empty = all apps"
                    class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background text-[11px] font-mono outline-none focus:border-primary"
                  />
                  <Button variant="outline" size="sm" @click="saveAppStreamPolicy">Save Policy</Button>
                </div>
                <div v-if="appConfigStatus" class="text-[11px] text-emerald-500">{{ appConfigStatus }}</div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2">
                <p class="font-medium text-foreground">Shared Desk Storage (Storage Hub &amp; WebDAV)</p>
                <p class="text-[11px] text-muted-foreground">Designate a Desk with large disk capacity as the Storage Hub, browse/upload files, or copy its WebDAV mount URL.</p>
                <Button variant="outline" size="sm" @click="showSettingsModal = false; showStorageModal = true">Open Shared Desk Storage</Button>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2">
                <p class="font-medium text-foreground">Desk Automation &amp; Isolation</p>
                <p class="text-[11px] text-muted-foreground">Git Worktrees for parallel agents, .env Secret Vault, and Scheduled Desk Jobs.</p>
                <div class="flex flex-wrap gap-2">
                  <Button variant="outline" size="sm" @click="openTools('worktrees')">Git Worktrees</Button>
                  <Button variant="outline" size="sm" @click="openTools('vault')">.env Vault</Button>
                  <Button variant="outline" size="sm" @click="openTools('cron')">Scheduled Jobs</Button>
                  <Button variant="outline" size="sm" @click="openSnippets('snippets')">Prompt Snippets</Button>
                  <Button variant="outline" size="sm" @click="openSnippets('context')">AGENTS.md Sync</Button>
                </div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Desk Diagnostics</p>
                    <p class="text-[11px] text-muted-foreground">Check PTY allocation, detected agents, Git, storage, auth, and Tailscale.</p>
                  </div>
                  <Button variant="outline" size="sm" :disabled="diagnosticsLoading" @click="runDiagnostics">
                    {{ diagnosticsLoading ? 'Checking...' : 'Run Check' }}
                  </Button>
                </div>
                <div v-if="diagnosticsError" class="text-[11px] text-destructive">{{ diagnosticsError }}</div>
                <div v-if="diagnosticsReport" class="space-y-1.5 pt-1">
                  <div
                    v-for="check in diagnosticsReport.checks"
                    :key="check.name"
                    class="flex items-center justify-between gap-2 text-[11px] rounded px-2 py-1 bg-background/70 border border-border/50"
                  >
                    <span class="font-mono font-medium text-foreground">{{ check.name }}</span>
                    <span class="truncate text-muted-foreground flex-1 text-right">{{ check.detail }}</span>
                    <Badge
                      variant="outline"
                      class="text-[9px] px-1.5 py-0 h-4 shrink-0 uppercase"
                      :class="check.status === 'ok' ? 'text-emerald-500 border-emerald-500/40' : check.status === 'warn' ? 'text-amber-500 border-amber-500/40' : 'text-destructive border-destructive/40'"
                    >
                      {{ check.status }}
                    </Badge>
                  </div>
                </div>
              </div>
            </div>

            <!-- Tab: Shared GPU -->
            <div v-else-if="settingsTab === 'gpu'" class="space-y-4">
              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Detected Local GPU Hardware</p>
                    <p class="text-[11px] text-muted-foreground">Backend: {{ gpuBackend }}</p>
                  </div>
                  <Button variant="outline" size="sm" :disabled="gpuLoading" @click="loadGpuHub">
                    {{ gpuLoading ? 'Probing...' : 'Refresh' }}
                  </Button>
                </div>
                <div v-if="gpuDevices.length === 0" class="text-[11px] text-muted-foreground">
                  No local CUDA/Metal GPU detected on this Desk. You can still connect this Desk to a remote GPU Hub below.
                </div>
                <div v-else class="space-y-1.5">
                  <div
                    v-for="(dev, idx) in gpuDevices"
                    :key="idx"
                    class="rounded border border-border bg-background px-2.5 py-2 flex items-center justify-between gap-2 text-xs"
                  >
                    <span class="font-medium text-foreground">{{ dev.name }}</span>
                    <span class="font-mono text-[11px] text-muted-foreground">
                      <template v-if="dev.vram_total_mb > 0">{{ Math.round(dev.vram_total_mb / 1024) }} GB VRAM</template>
                      <template v-if="dev.utilization_pct !== undefined"> · {{ dev.utilization_pct }}% util</template>
                      <template v-if="dev.temperature_c !== undefined"> · {{ dev.temperature_c }}°C</template>
                    </span>
                  </div>
                </div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-3">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Enable Shared GPU Hub</p>
                    <p class="text-[11px] text-muted-foreground">Advertise GPU inference endpoints to Nio Assemble stages &amp; remote Desks.</p>
                  </div>
                  <input v-model="gpuConfig.enabled" type="checkbox" class="h-4 w-4 accent-primary shrink-0" />
                </div>

                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Designate This Desk as GPU Hub</p>
                    <p class="text-[11px] text-muted-foreground">Route "Run on GPU Hub" stages to this machine.</p>
                  </div>
                  <input v-model="gpuConfig.is_hub" type="checkbox" class="h-4 w-4 accent-primary shrink-0" />
                </div>

                <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
                    <span>Ollama Endpoint (OLLAMA_HOST)</span>
                    <input v-model="gpuConfig.ollama_url" type="text" class="h-8 rounded border border-border bg-background px-2 text-xs font-mono text-foreground" />
                  </label>
                  <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
                    <span>OpenAI-Compatible Base URL</span>
                    <input v-model="gpuConfig.openai_base_url" type="text" placeholder="http://100.x.x.x:8000/v1" class="h-8 rounded border border-border bg-background px-2 text-xs font-mono text-foreground" />
                  </label>
                </div>

                <div class="flex items-center justify-between">
                  <span class="text-[11px] text-emerald-500">{{ gpuSaveStatus }}</span>
                  <Button size="sm" @click="saveGpuConfig">Save GPU Config</Button>
                </div>
              </div>
            </div>

            <!-- Tab 5: Sync (Export / Import) -->
            <div v-else class="space-y-4">
              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div>
                    <p class="font-medium text-foreground">Pair Mobile (QR Code)</p>
                    <p class="text-[11px] text-muted-foreground">Scan on your phone to open the Mobile Pane Deck and supervise running agents.</p>
                  </div>
                  <Button variant="outline" size="sm" :disabled="qrPairLoading" @click="loadMobilePairQr">
                    {{ qrPairLoading ? 'Generating...' : qrPairSvg ? 'Refresh QR' : 'Show QR' }}
                  </Button>
                </div>
                <div v-if="qrPairSvg" class="flex flex-col sm:flex-row items-center gap-3 pt-1">
                  <div
                    class="w-32 h-32 p-1.5 rounded-lg bg-white border border-border shrink-0 [&>svg]:w-full [&>svg]:h-full"
                    v-html="qrPairSvg"
                  ></div>
                  <div class="min-w-0 flex-1 space-y-2 w-full">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <Badge variant="outline" class="text-[9px]">{{ qrPairTailscale ? 'Tailscale' : 'Local / LAN' }}</Badge>
                      <Badge v-if="qrPairTokenIncluded" variant="secondary" class="text-[9px]">Token Included</Badge>
                    </div>
                    <div class="px-2 py-1.5 rounded border border-border bg-background text-[10px] font-mono break-all text-foreground">
                      {{ qrPairUrl }}
                    </div>
                    <Button variant="outline" size="sm" @click="copyMobilePairUrl">
                      {{ qrPairCopied ? 'Copied URL!' : 'Copy Pairing URL' }}
                    </Button>
                  </div>
                </div>
              </div>

              <div class="rounded-lg border border-border/60 bg-muted/40 p-3.5 space-y-2.5">
                <p class="font-medium text-foreground">Export Settings &amp; Desks</p>
                <p class="text-[11px] text-muted-foreground">Copy or download your agent, shell, theme, and Multi-Desk configuration to move to another machine.</p>
                <div class="flex items-center gap-2">
                  <Button variant="outline" size="sm" @click="copyConfigJson">Copy JSON</Button>
                  <Button variant="outline" size="sm" @click="downloadConfigJson">Download .json</Button>
                </div>
              </div>

              <div class="space-y-2">
                <label class="block font-medium text-foreground">Import Settings &amp; Desks JSON</label>
                <textarea
                  v-model="syncJsonInput"
                  rows="4"
                  placeholder='Paste exported JSON here...'
                  class="w-full p-2.5 rounded-md border border-border bg-background text-foreground text-[11px] font-mono outline-none focus:border-primary"
                ></textarea>
                <Button variant="outline" size="sm" :disabled="!syncJsonInput.trim()" @click="applyImportedConfig">Import &amp; Apply</Button>
              </div>

              <div v-if="syncStatus" class="text-[11px] text-primary">{{ syncStatus }}</div>
              <div v-if="syncError" class="text-[11px] text-destructive">{{ syncError }}</div>
            </div>
          </div>

      <template #footer>
        <span class="mr-auto text-[10px] text-muted-foreground">Changes save automatically</span>
        <Button variant="ghost" size="sm" @click="settingsStore.resetSettings()">Reset defaults</Button>
        <Button variant="default" size="sm" @click="showSettingsModal = false">Done</Button>
      </template>
    </AppModal>

    <DeskMemoryModal v-if="showMemoryModal" @close="showMemoryModal = false" />

    <SharedStorageModal v-if="showStorageModal" @close="showStorageModal = false" />

    <DeskClipboardModal v-if="showClipboardModal" @close="showClipboardModal = false" />

    <TaskQueueModal v-if="showQueueModal" @close="showQueueModal = false" />

    <TunnelManagerModal v-if="showTunnelModal" @close="showTunnelModal = false" />

    <HandoffModal
      v-if="showHandoffModal"
      :initial-draft="handoffDraft"
      @close="showHandoffModal = false; handoffDraft = null"
    />

    <LayoutProfilesModal v-if="showProfilesModal" @close="showProfilesModal = false" />

    <AlertRulesModal v-if="showAlertsModal" @close="showAlertsModal = false" />

    <PipelineRunnerModal v-if="showPipelinesModal" @close="showPipelinesModal = false" />

    <DeskToolsModal
      v-if="showToolsModal"
      :initialTab="toolsInitialTab"
      @close="showToolsModal = false"
    />

    <SnippetsContextModal
      v-if="showSnippetsModal"
      :initialTab="snippetsInitialTab"
      @close="showSnippetsModal = false"
    />

    <CommandPaletteModal
      v-if="showCommandPalette"
      @close="showCommandPalette = false"
      @openMemory="showMemoryModal = true"
      @openStorage="showStorageModal = true"
      @openSnippets="openSnippets"
      @openClipboard="showClipboardModal = true"
      @openQueue="showQueueModal = true"
      @openTunnels="showTunnelModal = true"
      @openHandoff="handoffDraft = null; showHandoffModal = true"
      @openProfiles="showProfilesModal = true"
      @openAlerts="showAlertsModal = true"
      @openPipelines="showPipelinesModal = true"
      @openAssemble="showAssembleModal = true"
      @openBakeoff="showBakeoffModal = true"
      @openCheckpoints="showCheckpointsModal = true"
      @openVoice="showVoiceModal = true"
      @openFleet="showFleetModal = true"
      @openApps="handleOpenApps"
      @openGlobalSearch="showGlobalSearchModal = true"
      @openGitPanel="showGitPanelModal = true"
      @openInspector="showInspectorModal = true"
      @openLauncher="showLauncherModal = true"
      @openShortcuts="showShortcutsModal = true"
      @openOnboarding="showOnboardingModal = true"
      @toggleFiles="toggleFileExplorer"
      @toggleMacros="toggleMacroBar"
      @toggleBroadcast="gridStore.toggleBroadcastAll()"
      @openTools="openTools"
      @openQuickSearch="openQuickSearch"
      @openSettings="showSettingsModal = true"
    />
    <QuickSearchModal
      v-if="showQuickSearch"
      :initialMode="quickSearchMode"
      @close="showQuickSearch = false"
      @openFile="handleQuickOpenFile"
    />

    <AssembleModal
      v-if="showAssembleModal"
      :initialGoal="assembleInitialGoal"
      :initialCwd="assembleInitialCwd"
      @close="showAssembleModal = false; assembleInitialGoal = ''; assembleInitialCwd = ''"
    />
    <BakeoffModal v-if="showBakeoffModal" @close="showBakeoffModal = false" />
    <CheckpointsModal v-if="showCheckpointsModal" @close="showCheckpointsModal = false" />
    <VoicePromptModal v-if="showVoiceModal" @close="showVoiceModal = false" />
    <FleetRunnerModal v-if="showFleetModal" @close="showFleetModal = false" />
    <AppsPickerModal
      v-if="showAppsModal"
      :initialDeskId="appsInitialDeskId"
      :initialQuery="appsInitialQuery"
      @close="showAppsModal = false"
    />
    <GlobalSearchModal v-if="showGlobalSearchModal" @close="showGlobalSearchModal = false" />
    <GitPanelModal v-if="showGitPanelModal" @close="showGitPanelModal = false" />
    <DeskInspectorModal v-if="showInspectorModal" @close="showInspectorModal = false" />
    <ProjectLauncherModal v-if="showLauncherModal" @close="showLauncherModal = false" />
    <ShortcutsModal v-if="showShortcutsModal" @close="showShortcutsModal = false" />
    <OnboardingModal v-if="showOnboardingModal" @close="showOnboardingModal = false" />
  </header>
</template>

<style scoped>
@media (display-mode: window-controls-overlay) {
  .app-toolbar {
    height: max(2.75rem, env(titlebar-area-height, 0px));
    padding-left: calc(env(titlebar-area-x, 0px) + 0.5rem);
    padding-right: calc(100% - env(titlebar-area-x, 0px) - env(titlebar-area-width, 100%) + 0.5rem);
    -webkit-app-region: drag;
  }

  .app-toolbar :deep(button),
  .app-toolbar :deep(input),
  .workspace-name {
    -webkit-app-region: no-drag;
  }
}
</style>
