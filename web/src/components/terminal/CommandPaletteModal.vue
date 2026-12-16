<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useGridStore } from '../../stores/gridStore'
import { useSessionStore } from '../../stores/sessionStore'
import { useDeskStore } from '../../stores/deskStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useProfileStore } from '../../stores/profileStore'
import { usePipelineStore } from '../../stores/pipelineStore'
import { useWebSocket } from '../../composables/useWebSocket'
import type { Desk } from '../../types'

interface PaletteItem {
  id: string
  category: string
  title: string
  subtitle?: string
  keepOpen?: boolean
  run: () => void | Promise<void>
}

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'openMemory'): void
  (e: 'openStorage'): void
  (e: 'openClipboard'): void
  (e: 'openQueue'): void
  (e: 'openTunnels'): void
  (e: 'openHandoff'): void
  (e: 'openProfiles'): void
  (e: 'openAlerts'): void
  (e: 'openPipelines'): void
  (e: 'openTools', tab: 'worktrees' | 'vault' | 'cron'): void
  (e: 'openSnippets', tab: 'snippets' | 'context'): void
  (e: 'openQuickSearch', mode: 'files' | 'history'): void
  (e: 'openAssemble'): void
  (e: 'openBakeoff'): void
  (e: 'openFleet'): void
  (e: 'openApps', payload?: { deskId?: string; query?: string }): void
  (e: 'openGlobalSearch'): void
  (e: 'openGitPanel'): void
  (e: 'openInspector'): void
  (e: 'openLauncher'): void
  (e: 'openShortcuts'): void
  (e: 'openOnboarding'): void
  (e: 'toggleFiles'): void
  (e: 'toggleMacros'): void
  (e: 'toggleBroadcast'): void
  (e: 'openCheckpoints'): void
  (e: 'openVoice'): void
  (e: 'openSettings'): void
}>()

const gridStore = useGridStore()
const sessionStore = useSessionStore()
const deskStore = useDeskStore()
const settingsStore = useSettingsStore()
const profileStore = useProfileStore()
const pipelineStore = usePipelineStore()
const ws = useWebSocket()

const search = ref('')
const selectedIndex = ref(0)
const inputEl = ref<HTMLInputElement | null>(null)
const toolPacks = ref<
  Array<{
    name: string
    description: string
    command: string
    cwd?: string
    category: string
    expose_mcp: boolean
    expose_palette: boolean
  }>
>([])

function deskHandle(d: Desk): string {
  return d.alias || d.hostname || d.name.toLowerCase().replace(/\s+/g, '-')
}

function matchDesksByMention(mention: string): Desk[] {
  const m = mention.toLowerCase()
  if (m === 'all') return deskStore.desks
  const exact = deskStore.desks.filter(
    (d) =>
      d.alias?.toLowerCase() === m ||
      d.name.toLowerCase() === m ||
      d.hostname?.toLowerCase() === m
  )
  if (exact.length > 0) return exact
  return deskStore.desks.filter(
    (d) =>
      d.alias?.toLowerCase().includes(m) ||
      d.name.toLowerCase().includes(m) ||
      d.hostname?.toLowerCase().includes(m)
  )
}

function looksLikeShellCommand(text: string): boolean {
  const t = text.trim()
  if (t.startsWith('!')) return true
  return /^(git|cargo|pnpm|npm|yarn|bun|ls|dir|cd|pwd|cat|echo|curl|docker|python|node|bash|sh|zsh|pwsh|powershell|make|cmake|go|rustc|rg|grep|find|mkdir|rm|cp|mv|kill|ps)\b/i.test(t)
}

function pickAgentForDesk(desk: Desk): string {
  const preferred = settingsStore.activeAgentCommand
  const avail = desk.available_agents
  if (!avail || avail.length === 0 || avail.includes(preferred)) {
    return preferred
  }
  return avail[0] || preferred
}

function dispatchToDesks(targets: Desk[], payload: string, mode: 'shell' | 'agent') {
  const cleanPayload = payload.replace(/^!/, '').trim()
  for (const desk of targets) {
    if (mode === 'shell') {
      const spawned = gridStore.addShellPane(undefined, desk.id)
      if (spawned && cleanPayload) {
        setTimeout(() => {
          ws.sendCommand(
            'pty_write',
            { sessionId: spawned.sessionId, data: `${cleanPayload}\r` },
            desk.id
          ).catch(() => {})
        }, 700)
      }
    } else {
      const agentCmd = pickAgentForDesk(desk)
      const spawned = gridStore.addPane(agentCmd, undefined, desk.id)
      if (spawned && cleanPayload) {
        setTimeout(() => {
          ws.sendCommand(
            'pty_write',
            { sessionId: spawned.sessionId, data: `${cleanPayload}\r` },
            desk.id
          ).catch(() => {})
        }, 1600)
      }
    }
  }
}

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

  // Workspace & global Tool Packs (.niocm/tools.json)
  const focused = gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
  const targetDesk = deskStore.getDesk(focused?.deskId)
  for (const tool of toolPacks.value) {
    if (!tool.expose_palette) continue
    items.push({
      id: `toolpack-${tool.name}`,
      category: tool.category || 'Tool Pack',
      title: tool.name,
      subtitle: tool.description || tool.command,
      run: () => dispatchToDesks([targetDesk], tool.command, 'shell'),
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
      id: 'act-quick-files',
      category: 'Action',
      title: 'Find File in Workspace (Ctrl+P)',
      subtitle: 'Fuzzy search active Desk directory and open in Editor',
      run: () => emit('openQuickSearch', 'files'),
    },
    {
      id: 'act-quick-history',
      category: 'Action',
      title: 'Search Command History Across Desks (Ctrl+H)',
      subtitle: 'Recall & re-run commands from any Desk',
      run: () => emit('openQuickSearch', 'history'),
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
      id: 'act-snippets',
      category: 'Action',
      title: 'Open Prompt & Snippet Library',
      subtitle: 'Insert reusable /review, /fix-tests, and shell runbooks',
      run: () => emit('openSnippets', 'snippets'),
    },
    {
      id: 'act-context',
      category: 'Action',
      title: 'Sync Shared AGENTS.md Context',
      subtitle: 'Generate AGENTS.md & CLAUDE.md from repo + NioDB memories',
      run: () => emit('openSnippets', 'context'),
    },
    {
      id: 'act-clipboard',
      category: 'Action',
      title: 'Open Cross-Desk Clipboard',
      subtitle: 'Sync snippets and logs across Local, remote Desks, and mobile',
      run: () => emit('openClipboard'),
    },
    {
      id: 'act-assemble',
      category: 'Action',
      title: 'Open Nio Assemble (Nio Rhino Orchestrator)',
      subtitle: 'Assign Planning, Developing, Verifying, and Auditing roles across Desks',
      run: () => emit('openAssemble'),
    },
    {
      id: 'act-bakeoff',
      category: 'Action',
      title: 'Open Side-by-Side Agent Bake-Off',
      subtitle: 'Run 1 prompt across 2 agents in isolated worktrees and pick the winner',
      run: () => emit('openBakeoff'),
    },
    {
      id: 'act-fleet',
      category: 'Action',
      title: 'Open Distributed Fleet Runner',
      subtitle: 'Run Playwright, Vitest, Cargo, or builds across 2-3 or all Desks simultaneously',
      run: () => emit('openFleet'),
    },
    {
      id: 'act-apps',
      category: 'Action',
      title: 'Open Desk Apps & Window Control',
      subtitle: 'Search, launch, focus, resize, or close GUI apps across Desks',
      run: () => emit('openApps'),
    },
    {
      id: 'act-global-search',
      category: 'Action',
      title: 'Global Code Search (Ctrl+Shift+F)',
      subtitle: 'Search text across workspace files on the active Desk',
      run: () => emit('openGlobalSearch'),
    },
    {
      id: 'act-git-panel',
      category: 'Action',
      title: 'Open Git Stage & Diff Panel',
      subtitle: 'Inspect diffs, stage/unstage files & hunks, switch branches, commit & push',
      run: () => emit('openGitPanel'),
    },
    {
      id: 'act-inspector',
      category: 'Action',
      title: 'Open Desk Process, Port & Log Inspector',
      subtitle: 'Inspect listening ports, top CPU/RAM processes, and live log tails',
      run: () => emit('openInspector'),
    },
    {
      id: 'act-files-explorer',
      category: 'Action',
      title: 'Toggle Workspace File Explorer',
      subtitle: 'Browse, create, rename, and delete files in the active Desk workspace',
      run: () => emit('toggleFiles'),
    },
    {
      id: 'act-macros',
      category: 'Action',
      title: 'Toggle Pinned Quick-Macro Bar',
      subtitle: 'Run pinned 1-click commands and prompts in the focused pane',
      run: () => emit('toggleMacros'),
    },
    {
      id: 'act-launcher',
      category: 'Action',
      title: 'Open Project Scripts & Compose Launcher',
      subtitle: 'Run package.json, Cargo, Makefile scripts, or Docker Compose services',
      run: () => emit('openLauncher'),
    },
    {
      id: 'act-shortcuts',
      category: 'Action',
      title: 'Open Keyboard Shortcuts & Keybindings (Ctrl+/)',
      subtitle: 'Search all shortcuts or remap modal keybindings',
      run: () => emit('openShortcuts'),
    },
    {
      id: 'act-onboarding',
      category: 'Action',
      title: 'Open Quick-Start & Desk Readiness Wizard',
      subtitle: 'Check environment readiness and launch 1-click starter workspaces',
      run: () => emit('openOnboarding'),
    },
    {
      id: 'act-broadcast',
      category: 'Action',
      title: 'Toggle Broadcast Input Across All Panes',
      subtitle: 'Mirror typed keystrokes to all open terminal panes simultaneously',
      run: () => emit('toggleBroadcast'),
    },
    {
      id: 'act-lock-pane',
      category: 'Layout',
      title: 'Toggle Lock / Pin on Focused Pane',
      subtitle: 'Prevent accidental Alt+W closing of important servers or agents',
      run: () => {
        if (gridStore.focusedPaneId) gridStore.toggleLockPane(gridStore.focusedPaneId)
      },
    },
    {
      id: 'act-preset-12',
      category: 'Layout',
      title: 'Apply Layout Preset: 1+2 Focus',
      subtitle: 'Wide primary pane with 2 stacked side panes',
      run: () => gridStore.applyQuickPreset('1+2'),
    },
    {
      id: 'act-preset-22',
      category: 'Layout',
      title: 'Apply Layout Preset: 2x2 Grid',
      subtitle: 'Balanced 4-pane grid',
      run: () => gridStore.applyQuickPreset('2x2'),
    },
    {
      id: 'act-preset-3col',
      category: 'Layout',
      title: 'Apply Layout Preset: 3-Column',
      subtitle: 'Three equal side-by-side panes',
      run: () => gridStore.applyQuickPreset('3-col'),
    },
    {
      id: 'act-checkpoints',
      category: 'Action',
      title: 'Open Instant Agent Checkpoints & Rollback',
      subtitle: 'Snapshot working tree before agent runs and restore in 1 second',
      run: () => emit('openCheckpoints'),
    },
    {
      id: 'act-voice',
      category: 'Action',
      title: 'Open Push-to-Talk Prompt Bar (Ctrl+Space)',
      subtitle: 'Speak or type a prompt and send it straight to the active pane',
      run: () => emit('openVoice'),
    },
    {
      id: 'act-pipelines',
      category: 'Action',
      title: 'Open Agentic Pipeline Runner',
      subtitle: 'Chain commands and AI agent prompts across Desks',
      run: () => emit('openPipelines'),
    },
    ...pipelineStore.allPipelines.map((pipe) => ({
      id: `pipe-${pipe.id}`,
      category: 'Pipeline',
      title: `Run Pipeline: ${pipe.name}`,
      subtitle: pipe.description || `${pipe.steps.length} steps`,
      run: () => {
        void pipelineStore.runPipeline(pipe.id)
      },
    })),
    {
      id: 'act-alerts',
      category: 'Action',
      title: 'Agent Alert Rules & Webhooks',
      subtitle: 'Configure Desktop Notifications and Slack / Discord webhooks',
      run: () => emit('openAlerts'),
    },
    {
      id: 'act-profiles',
      category: 'Action',
      title: 'Saved Desk Workspaces & Layout Profiles',
      subtitle: 'Save current pane layout or launch a saved multi-pane profile',
      run: () => emit('openProfiles'),
    },
    ...profileStore.allProfiles.map((prof) => ({
      id: `profile-${prof.id}`,
      category: 'Layout Profile',
      title: `Launch Layout: ${prof.name}`,
      subtitle: prof.description || `${prof.panes.length} panes`,
      run: () => {
        void profileStore.applyProfile(prof.id, 'replace')
      },
    })),
    {
      id: 'act-handoff',
      category: 'Action',
      title: 'Open Agent Session Handoff',
      subtitle: 'Transfer context between open panes, Queue, or a new agent pane',
      run: () => emit('openHandoff'),
    },
    {
      id: 'act-tunnels',
      category: 'Action',
      title: 'Open Tunnel Manager',
      subtitle: 'Inspect, open, copy, or stop active remote port forwards',
      run: () => emit('openTunnels'),
    },
    {
      id: 'act-queue',
      category: 'Action',
      title: 'Open Auto-Dispatch Prompt Queue',
      subtitle: 'Queue prompts and route to idle agent panes by Desk resources',
      run: () => emit('openQueue'),
    },
    {
      id: 'act-worktrees',
      category: 'Action',
      title: 'Git Worktree Agent Isolation',
      subtitle: 'Create isolated branches for parallel agents',
      run: () => emit('openTools', 'worktrees'),
    },
    {
      id: 'act-vault',
      category: 'Action',
      title: 'Open .env Secret Vault',
      subtitle: 'Manage and write .env files across Desks',
      run: () => emit('openTools', 'vault'),
    },
    {
      id: 'act-cron',
      category: 'Action',
      title: 'Open Scheduled Desk Jobs (Cron)',
      subtitle: 'Schedule recurring builds & agent checks',
      run: () => emit('openTools', 'cron'),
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

const routeItems = computed<PaletteItem[]>(() => {
  const raw = search.value.trimStart()
  if (!raw.startsWith('@') && !raw.startsWith('#')) return []

  // Case 1: User is typing @mention without payload yet -> autocomplete handles
  if (raw.startsWith('@') && !raw.includes(' ')) {
    const partial = raw.slice(1).toLowerCase()
    const items: PaletteItem[] = []
    if ('all'.includes(partial)) {
      items.push({
        id: 'mention-all',
        category: 'Mention',
        title: '@all',
        subtitle: `Broadcast to all ${deskStore.desks.length} Desks`,
        keepOpen: true,
        run: () => {
          search.value = '@all '
          nextTick(() => inputEl.value?.focus())
        },
      })
    }
    for (const d of deskStore.desks) {
      const handle = deskHandle(d)
      if (
        !partial ||
        handle.includes(partial) ||
        d.name.toLowerCase().includes(partial) ||
        (d.hostname && d.hostname.toLowerCase().includes(partial))
      ) {
        items.push({
          id: `mention-${d.id}`,
          category: 'Mention',
          title: `@${handle}`,
          subtitle: `${d.name}${d.available_agents?.length ? ` · ${d.available_agents.join(', ')}` : ''}`,
          keepOpen: true,
          run: () => {
            search.value = `@${handle} `
            nextTick(() => inputEl.value?.focus())
          },
        })
      }
    }
    return items
  }

  // Case 2: @desk <payload> or #<intent>
  let targets: Desk[] = []
  let payload = ''
  if (raw.startsWith('@')) {
    const spaceIdx = raw.indexOf(' ')
    const mention = raw.slice(1, spaceIdx).trim()
    payload = raw.slice(spaceIdx + 1).trim()
    targets = matchDesksByMention(mention)
  } else {
    const focused = gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId)
    targets = [deskStore.getDesk(focused?.deskId)]
    payload = raw.slice(1).trim()
  }

  if (!payload || targets.length === 0) return []

  const targetNames = targets.length === deskStore.desks.length && targets.length > 1
    ? 'All Desks'
    : targets.map((d) => d.name).join(', ')
  const isShell = looksLikeShellCommand(payload)
  const items: PaletteItem[] = []

  if (targets.length === 1) {
    const t = targets[0]
    items.push({
      id: 'route-app-pull',
      category: 'Desk App',
      title: `Search & Launch App "${payload}" on ${t.name}`,
      subtitle: 'Open Desk Apps & Window Control',
      run: () => emit('openApps', { deskId: t.id, query: payload }),
    })
  }

  if (isShell) {
    items.push({
      id: 'route-shell-primary',
      category: 'Router',
      title: `Run in Shell on ${targetNames}`,
      subtitle: payload.replace(/^!/, ''),
      run: () => dispatchToDesks(targets, payload, 'shell'),
    })
    items.push({
      id: 'route-agent-alt',
      category: 'Router',
      title: `Ask AI Agent on ${targetNames}`,
      subtitle: payload,
      run: () => dispatchToDesks(targets, payload, 'agent'),
    })
  } else {
    items.push({
      id: 'route-agent-primary',
      category: 'Router',
      title: `Ask AI Agent on ${targetNames}`,
      subtitle: payload,
      run: () => dispatchToDesks(targets, payload, 'agent'),
    })
    items.push({
      id: 'route-shell-alt',
      category: 'Router',
      title: `Run in Shell on ${targetNames}`,
      subtitle: payload,
      run: () => dispatchToDesks(targets, payload, 'shell'),
    })
  }

  return items
})

const filtered = computed(() => {
  if (routeItems.value.length > 0) {
    return routeItems.value.slice(0, 14)
  }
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
  if (!item.keepOpen) {
    emit('close')
  }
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
  const focused = gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
  const cwd = focused?.cwd && focused.cwd !== '~' ? focused.cwd : ''
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        focused?.deskId || 'local',
        `/api/toolpacks${cwd ? `?cwd=${encodeURIComponent(cwd)}` : ''}`
      )
    )
    const data = await res.json()
    if (data?.ok && Array.isArray(data.tools)) {
      toolPacks.value = data.tools
    }
  } catch {
    // Best-effort load; palette still works offline
  }
})
</script>

<template>
  <Teleport to="body">
    <div
      class="fixed inset-0 z-50 flex items-start justify-center bg-black/60 backdrop-blur-sm pt-[12vh] px-4"
      @click.self="emit('close')"
    >
      <div
        class="w-full max-w-lg rounded-xl border border-border ring-1 ring-white/10 bg-card shadow-2xl overflow-hidden"
        @keydown="handleKeydown"
      >
      <div class="flex items-center gap-2 border-b border-border/70 px-3.5 py-2.5">
        <span class="text-xs text-muted-foreground font-mono">⌘K</span>
        <input
          ref="inputEl"
          v-model="search"
          type="text"
          placeholder="Type @desk or #intent, or search panes, shortcuts, actions…"
          class="min-w-0 flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground outline-none"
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
  </Teleport>
</template>
