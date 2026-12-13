<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { useSessionStore } from '../../stores/sessionStore'
import { useGridStore, MAX_PANES } from '../../stores/gridStore'
import { useSettingsStore, type DeskOs } from '../../stores/settingsStore'
import { useDeskStore } from '../../stores/deskStore'
import { usePwa } from '../../composables/usePwa'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import AppModal from '../ui/AppModal.vue'
import DeskMemoryModal from '../terminal/DeskMemoryModal.vue'
import SharedStorageModal from '../terminal/SharedStorageModal.vue'
import CommandPaletteModal from '../terminal/CommandPaletteModal.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Robot01Icon, Add01Icon, KeyboardIcon, Settings01Icon, FolderOpenIcon } from '@hugeicons/core-free-icons'

const sessionStore = useSessionStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const deskStore = useDeskStore()
const { canInstall, isInstalled, needRefresh, installError, install, reviewUpdate } = usePwa()

const isEditingSession = ref(false)
const sessionNameInput = ref('')
const sessionInput = ref<HTMLInputElement | null>(null)
const showShortcutsModal = ref(false)
const showSettingsModal = ref(false)
const showMemoryModal = ref(false)
const showStorageModal = ref(false)
const showCommandPalette = ref(false)
const settingsTab = ref<'agent' | 'appearance' | 'terminal' | 'sync'>('agent')

function handlePaletteShortcut(ev: KeyboardEvent) {
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k') {
    ev.preventDefault()
    showCommandPalette.value = !showCommandPalette.value
  }
}

onMounted(() => {
  window.addEventListener('keydown', handlePaletteShortcut)
})

onUnmounted(() => {
  window.removeEventListener('keydown', handlePaletteShortcut)
})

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
        <Badge variant="outline" class="text-[9px] px-1.5 py-0 h-4 border-border font-normal bg-muted/40 text-muted-foreground">
          Agentic Terminal
        </Badge>
      </div>

      <div class="h-4 w-px bg-border mx-1"></div>

      <!-- Current Session Name -->
      <div class="workspace-name flex items-center gap-1.5 text-xs">
        <HugeiconsIcon :icon="FolderOpenIcon" class="w-3.5 h-3.5 text-muted-foreground" />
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
        class="h-7 text-xs gap-1.5 font-normal"
      >
        <HugeiconsIcon :icon="Robot01Icon" class="w-3.5 h-3.5" />
        <span>+ {{ settingsStore.activeAgentLabel }}</span>
      </Button>

      <!-- Add Regular Shell -->
      <Button 
        variant="outline" 
        size="sm" 
        @click="gridStore.addShellPane()"
        :disabled="gridStore.activePanes.length >= MAX_PANES"
        title="Spawn Shell Pane (Alt+Shift+N)"
        class="h-7 text-xs gap-1 font-normal"
      >
        <HugeiconsIcon :icon="Add01Icon" class="w-3.5 h-3.5" />
        <span>Shell</span>
      </Button>


      <!-- Command Palette Button -->
      <Button
        variant="ghost"
        size="sm"
        @click="showCommandPalette = true"
        title="Command Palette (Ctrl+K / Cmd+K)"
        class="h-7 text-[11px] px-2 font-mono text-muted-foreground hover:text-foreground"
      >
        <span>⌘K</span>
      </Button>

      <!-- Shared Desk Memory Button -->
      <Button
        variant="ghost"
        size="sm"
        @click="showMemoryModal = true"
        title="Shared Desk Memory (NioDB + Dolphin)"
        class="h-7 text-xs gap-1 font-normal text-muted-foreground hover:text-foreground"
      >
        <span>Memory</span>
      </Button>

      <!-- Shared Desk Storage Button -->
      <Button
        variant="ghost"
        size="sm"
        @click="showStorageModal = true"
        title="Shared Desk Storage (Storage Hub + WebDAV)"
        class="h-7 text-xs gap-1 font-normal text-muted-foreground hover:text-foreground"
      >
        <span>Storage</span>
      </Button>

      <!-- Settings Dialog Button -->
      <Button
        variant="ghost"
        size="icon"
        @click="showSettingsModal = !showSettingsModal"
        title="NioCM Settings"
        class="h-7 w-7 text-muted-foreground hover:text-foreground"
      >
        <HugeiconsIcon :icon="Settings01Icon" class="w-3.5 h-3.5" />
      </Button>

      <!-- Keyboard shortcuts -->
      <Button
        variant="ghost"
        size="icon"
        @click="showShortcutsModal = !showShortcutsModal"
        title="Keyboard Shortcuts"
        class="h-7 w-7 text-muted-foreground hover:text-foreground"
      >
        <HugeiconsIcon :icon="KeyboardIcon" class="w-3.5 h-3.5" />
      </Button>

    </div>

    <AppModal v-if="showSettingsModal" title="Settings" description="Make your workspace feel right." @close="showSettingsModal = false">
      <template #icon><HugeiconsIcon :icon="Settings01Icon" class="w-4 h-4" /></template>
          <div class="space-y-4">
            <!-- Tabs -->
            <div class="grid grid-cols-4 gap-1 rounded-lg bg-muted/60 p-1 text-[11px]">
              <button
                v-for="tab in [
                  { id: 'agent', label: 'Agent & Shell' },
                  { id: 'appearance', label: 'Appearance' },
                  { id: 'terminal', label: 'Terminal' },
                  { id: 'sync', label: 'Sync' },
                ]"
                :key="tab.id"
                type="button"
                @click="settingsTab = tab.id as any"
                :class="[
                  'rounded-md px-2 py-1.5 font-medium transition-colors truncate',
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

            <!-- Tab 4: Sync (Export / Import & Shared Desk Memory) -->
            <div v-else class="space-y-4">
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

    <CommandPaletteModal
      v-if="showCommandPalette"
      @close="showCommandPalette = false"
      @openMemory="showMemoryModal = true"
      @openStorage="showStorageModal = true"
      @openSettings="showSettingsModal = true"
    />

    <AppModal v-if="showShortcutsModal" title="Keyboard shortcuts" description="Move between panes and manage your workspace." @close="showShortcutsModal = false">
      <template #icon><HugeiconsIcon :icon="KeyboardIcon" class="w-4 h-4" /></template>
          <div class="space-y-4">
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Swap Pane Position</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + ↑ / ↓ / ← / →</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Focus Spatial Neighbor</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + Shift + ↑ / ↓ / ← / →</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Maximize / Restore Pane</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + Z or Alt + Enter</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Spawn New Nio Agent</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + N</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Spawn New Shell</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + Shift + N</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Close Active Pane</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + W</kbd>
            </div>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <span class="text-foreground">Jump to Pane 1 to 10</span>
              <kbd class="w-fit shrink-0 whitespace-nowrap px-2 py-1 bg-muted/60 rounded-md text-[10px] text-muted-foreground">Alt + 1 ... Alt + 0</kbd>
            </div>
          </div>

      <template #footer>
        <Button variant="default" size="sm" @click="showShortcutsModal = false">Got it</Button>
      </template>
    </AppModal>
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
