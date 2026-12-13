<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useGridStore } from '../../stores/gridStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useDeskStore } from '../../stores/deskStore'
import { useSettingsStore } from '../../stores/settingsStore'

interface PaletteItem {
  id: string
  category: string
  title: string
  subtitle?: string
  run: () => void | Promise<void>
}

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'openMemory'): void
  (e: 'openStorage'): void
  (e: 'openSettings'): void
}>()

const gridStore = useGridStore()
const sessionStore = useSessionStore()
const deskStore = useDeskStore()
const settingsStore = useSettingsStore()

const search = ref('')
const selectedIndex = ref(0)
const inputEl = ref<HTMLInputElement | null>(null)

const allItems = computed<PaletteItem[]>(() => {
  const items: PaletteItem[] = []

  // Panes in current workspace
  for (const pane of gridStore.activePanes) {
    items.push({
      id: `pane-${pane.id}`,
      category: 'Pane',
      title: `#${pane.sequenceId || 1} ${pane.title}`,
      subtitle: `${deskStore.deskLabel(pane.deskId)} · ${pane.cwd || '~'}`,
      run: () => gridStore.setFocused(pane.id),
    })
  }

  // Quick actions
  items.push(
    {
      id: 'act-agent',
      category: 'Action',
      title: `Spawn ${settingsStore.activeAgentLabel} Agent Pane`,
      subtitle: 'Alt+N',
      run: () => { gridStore.addPane(settingsStore.activeAgentCommand) },
    },
    {
      id: 'act-shell',
      category: 'Action',
      title: 'Spawn Shell Pane',
      subtitle: 'Alt+Shift+N',
      run: () => { gridStore.addShellPane() },
    },
    {
      id: 'act-memory',
      category: 'Action',
      title: 'Open Shared Desk Memory (NioDB + Dolphin)',
      subtitle: 'Search & recall across Desks',
      run: () => emit('openMemory'),
    },
    {
      id: 'act-storage',
      category: 'Action',
      title: 'Open Shared Desk Storage (Hub + WebDAV)',
      subtitle: 'Browse, upload, or mount Hub Desk storage',
      run: () => emit('openStorage'),
    },
    {
      id: 'act-settings',
      category: 'Action',
      title: 'Open NioCM Settings',
      subtitle: 'Agents, themes, shells, sync',
      run: () => emit('openSettings'),
    },
    {
      id: 'act-snapshot',
      category: 'Action',
      title: 'Save Pane Scrollback Snapshots',
      subtitle: 'Persist active panes for server restarts',
      run: async () => {
        try {
          await fetch(deskStore.deskHttpUrl('local', '/api/snapshots'), { method: 'POST' })
        } catch (_) {}
      },
    }
  )

  // Desks
  for (const desk of deskStore.desks) {
    items.push({
      id: `desk-shell-${desk.id}`,
      category: 'Desk',
      title: `New Shell on ${desk.name}`,
      subtitle: `${desk.hostname || desk.url}`,
      run: () => { gridStore.addShellPane(undefined, desk.id) },
    })
    items.push({
      id: `desk-agent-${desk.id}`,
      category: 'Desk',
      title: `New ${settingsStore.activeAgentLabel} on ${desk.name}`,
      subtitle: `${desk.hostname || desk.url}`,
      run: () => { gridStore.addPane(settingsStore.activeAgentCommand, undefined, desk.id) },
    })
  }

  // Workspaces
  for (const ws of sessionStore.sessions) {
    items.push({
      id: `ws-${ws.id}`,
      category: 'Workspace',
      title: `Switch to ${ws.name}`,
      subtitle: ws.id === sessionStore.activeSessionId ? 'Active' : undefined,
      run: () => sessionStore.switchSession(ws.id),
    })
  }

  // Keyboard shortcuts reference
  items.push(
    {
      id: 'kb-close',
      category: 'Shortcut',
      title: 'Close Active Pane',
      subtitle: 'Alt + W',
      run: () => {
        if (gridStore.focusedPaneId) gridStore.closePane(gridStore.focusedPaneId)
      },
    },
    {
      id: 'kb-swap',
      category: 'Shortcut',
      title: 'Swap Pane Position',
      subtitle: 'Alt + ↑ / ↓ / ← / →',
      run: () => {},
    },
    {
      id: 'kb-focus',
      category: 'Shortcut',
      title: 'Focus Spatial Neighbor Pane',
      subtitle: 'Alt + Shift + ↑ / ↓ / ← / →',
      run: () => {},
    },
    {
      id: 'kb-zoom',
      category: 'Shortcut',
      title: 'Maximize / Restore Active Pane',
      subtitle: 'Alt + Z or Alt + Enter',
      run: () => {},
    },
    {
      id: 'kb-jump',
      category: 'Shortcut',
      title: 'Jump to Pane 1 to 10',
      subtitle: 'Alt + 1 ... Alt + 0',
      run: () => {},
    }
  )

  return items
})

const filtered = computed(() => {
  const q = search.value.trim().toLowerCase()
  if (!q) return allItems.value.slice(0, 14)
  return allItems.value
    .filter(
      (i) =>
        i.title.toLowerCase().includes(q) ||
        i.category.toLowerCase().includes(q) ||
        (i.subtitle && i.subtitle.toLowerCase().includes(q))
    )
    .slice(0, 14)
})

watch(filtered, () => {
  selectedIndex.value = 0
})

function executeItem(item?: PaletteItem) {
  if (!item) return
  item.run()
  emit('close')
}

function handleKeydown(ev: KeyboardEvent) {
  if (ev.key === 'Escape') {
    ev.preventDefault()
    emit('close')
  } else if (ev.key === 'ArrowDown') {
    ev.preventDefault()
    if (filtered.value.length > 0) {
      selectedIndex.value = (selectedIndex.value + 1) % filtered.value.length
    }
  } else if (ev.key === 'ArrowUp') {
    ev.preventDefault()
    if (filtered.value.length > 0) {
      selectedIndex.value =
        (selectedIndex.value - 1 + filtered.value.length) % filtered.value.length
    }
  } else if (ev.key === 'Enter') {
    ev.preventDefault()
    executeItem(filtered.value[selectedIndex.value])
  }
}

onMounted(async () => {
  await nextTick()
  inputEl.value?.focus()
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-start justify-center bg-black/50 backdrop-blur-xs pt-[12vh] px-4"
    @click.self="emit('close')"
  >
    <div
      class="w-full max-w-lg rounded-xl border border-border bg-card shadow-2xl overflow-hidden"
      @keydown="handleKeydown"
    >
      <div class="flex items-center gap-2 border-b border-border/70 px-3.5 py-2.5">
        <span class="text-xs text-muted-foreground font-mono">⌘K</span>
        <input
          ref="inputEl"
          v-model="search"
          type="text"
          placeholder="Search panes, desks, shortcuts, or actions…"
          class="flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground outline-none"
        />
        <kbd class="px-1.5 py-0.5 rounded bg-muted text-[10px] text-muted-foreground">Esc</kbd>
      </div>

      <div class="max-h-80 overflow-y-auto p-1.5 space-y-0.5">
        <div
          v-if="filtered.length === 0"
          class="px-3 py-6 text-center text-xs text-muted-foreground"
        >
          No matching commands or panes.
        </div>
        <button
          v-for="(item, idx) in filtered"
          :key="item.id"
          type="button"
          class="flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left transition-colors"
          :class="idx === selectedIndex ? 'bg-primary/12 text-foreground' : 'text-foreground/85 hover:bg-muted/70'"
          @mouseenter="selectedIndex = idx"
          @click="executeItem(item)"
        >
          <div class="min-w-0 flex-1">
            <div class="text-xs font-medium truncate">{{ item.title }}</div>
            <div v-if="item.subtitle" class="text-[10px] text-muted-foreground truncate">
              {{ item.subtitle }}
            </div>
          </div>
          <span class="shrink-0 rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
            {{ item.category }}
          </span>
        </button>
      </div>
    </div>
  </div>
</template>
