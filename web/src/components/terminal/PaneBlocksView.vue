<script setup lang="ts">
import { ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

export interface CommandBlock {
  id: string
  command: string
  cwd: string
  startedAt: number
  durationMs?: number
  exitCode?: number
  status: 'running' | 'success' | 'error' | 'done'
  output: string
  collapsed: boolean
}

const props = defineProps<{
  blocks: CommandBlock[]
  deskId: string
  sessionId: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'rerun', command: string, targetDeskId?: string): void
  (e: 'clear'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const ws = useWebSocket()

const copiedId = ref<string | null>(null)
const savedId = ref<string | null>(null)
const rerunDeskMenuId = ref<string | null>(null)

function formatDuration(ms?: number): string {
  if (ms === undefined) return '…'
  if (ms < 1000) return `${ms}ms`
  return `${(ms / 1000).toFixed(1)}s`
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

async function copyOutput(block: CommandBlock) {
  const text = block.output || block.command
  try {
    await navigator.clipboard.writeText(text)
    copiedId.value = block.id
    setTimeout(() => {
      if (copiedId.value === block.id) copiedId.value = null
    }, 1500)
  } catch (_) {}
}

async function saveToMemory(block: CommandBlock) {
  const desk = deskStore.getDesk(props.deskId)
  const summary = `Ran "${block.command}" in ${block.cwd}: ${(block.output || 'completed').slice(0, 220)}`
  try {
    const url = deskStore.deskHttpUrl(props.deskId || 'local', '/api/memory')
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        desk_id: desk.hostname || desk.id,
        desk_name: desk.name,
        cwd: block.cwd,
        summary,
        commands: [block.command],
        tags: ['command-block'],
        force: true,
      }),
    })
    const data = await res.json()
    if (data?.ok) {
      savedId.value = block.id
      setTimeout(() => {
        if (savedId.value === block.id) savedId.value = null
      }, 1800)
    }
  } catch (_) {}
}

async function askAiAboutBlock(block: CommandBlock) {
  const agentPane = gridStore.activePanes.find((p) => settingsStore.isAgentCommand(p.shell))
  const exitLine = block.exitCode !== undefined ? `\nExit Code: ${block.exitCode}` : ''
  const prompt = `Explain and help fix this command output from ${block.cwd}:\nCommand: ${block.command}${exitLine}\nOutput:\n${(block.output || '').slice(-1200)}`

  if (agentPane) {
    try {
      await ws.sendCommand(
        'pty_write',
        { sessionId: agentPane.sessionId, data: `${prompt}\r` },
        agentPane.deskId || 'local'
      )
      gridStore.setFocused(agentPane.id)
      emit('close')
      return
    } catch (_) {}
  }

  // Fallback: spawn an agent pane and send prompt after brief startup
  const spawned = gridStore.addPane(settingsStore.activeAgentCommand, undefined, props.deskId)
  if (spawned) {
    emit('close')
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        { sessionId: spawned.sessionId, data: `${prompt}\r` },
        spawned.deskId || 'local'
      ).catch(() => {})
    }, 1500)
  }
}
</script>

<template>
  <div class="absolute inset-0 z-30 flex flex-col bg-background/95 backdrop-blur-xs">
    <div class="flex items-center justify-between gap-2 border-b border-border/70 bg-card/80 px-3 py-1.5">
      <div class="flex items-center gap-2">
        <span class="text-xs font-medium text-foreground">Command Blocks</span>
        <Badge variant="secondary" class="text-[10px]">{{ blocks.length }}</Badge>
      </div>
      <div class="flex items-center gap-1.5">
        <Button
          v-if="blocks.length > 0"
          variant="ghost"
          size="sm"
          class="h-6 text-[11px] text-muted-foreground"
          @click="emit('clear')"
        >
          Clear
        </Button>
        <Button variant="outline" size="sm" class="h-6 text-[11px]" @click="emit('close')">
          Back to Terminal
        </Button>
      </div>
    </div>

    <div class="flex-1 overflow-y-auto p-3 space-y-2.5">
      <div
        v-if="blocks.length === 0"
        class="flex flex-col items-center justify-center py-12 text-center text-xs text-muted-foreground"
      >
        <p class="font-medium text-foreground/80">No command blocks captured yet</p>
        <p class="mt-1 text-[11px]">Run any command in this pane to see structured blocks with duration, output, and 1-click AI/memory actions.</p>
      </div>

      <div
        v-for="block in [...blocks].reverse()"
        :key="block.id"
        class="rounded-lg border bg-card/90 shadow-xs overflow-hidden"
        :class="block.status === 'error' ? 'border-destructive/50' : 'border-border/70'"
      >
        <!-- Block Header -->
        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-muted/35 border-b border-border/50">
          <button
            type="button"
            class="flex items-center gap-2 min-w-0 flex-1 text-left"
            @click="block.collapsed = !block.collapsed"
          >
            <span class="text-[10px] text-muted-foreground">{{ block.collapsed ? '▶' : '▼' }}</span>
            <code class="text-xs font-mono font-medium text-foreground truncate">$ {{ block.command }}</code>
          </button>

          <div class="flex items-center gap-1.5 shrink-0">
            <span class="text-[10px] text-muted-foreground font-mono">{{ block.cwd }}</span>
            <Badge
              variant="outline"
              :class="`text-[10px] tabular-nums ${
                block.status === 'running'
                  ? 'border-primary/40 text-primary'
                  : block.status === 'error'
                    ? 'border-destructive/50 text-destructive'
                    : 'border-emerald-500/40 text-emerald-600 dark:text-emerald-400'
              }`"
            >
              {{
                block.status === 'running'
                  ? 'running'
                  : block.exitCode !== undefined
                    ? `exit ${block.exitCode} · ${formatDuration(block.durationMs)}`
                    : formatDuration(block.durationMs)
              }}
            </Badge>
            <span class="text-[10px] text-muted-foreground">{{ formatTime(block.startedAt) }}</span>
          </div>
        </div>

        <!-- Block Output -->
        <pre
          v-if="!block.collapsed && block.output"
          class="max-h-56 overflow-y-auto px-3 py-2 text-[11px] font-mono text-foreground/90 whitespace-pre-wrap break-words leading-relaxed bg-background/60"
        >{{ block.output }}</pre>

        <!-- Block Actions -->
        <div class="flex flex-wrap items-center justify-end gap-1.5 px-3 py-1.5 bg-muted/20 border-t border-border/40">
          <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="copyOutput(block)">
            {{ copiedId === block.id ? 'Copied!' : 'Copy Output' }}
          </Button>
          <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="saveToMemory(block)">
            {{ savedId === block.id ? 'Saved to NioDB!' : 'Save to Memory' }}
          </Button>
          <Button
            :variant="block.status === 'error' ? 'default' : 'ghost'"
            size="sm"
            class="h-6 text-[10px]"
            @click="askAiAboutBlock(block)"
          >
            {{ block.status === 'error' ? 'Fix with AI' : 'Ask AI' }}
          </Button>
          <div class="relative">
            <Button
              variant="outline"
              size="sm"
              class="h-6 text-[10px]"
              @click="emit('rerun', block.command)"
            >
              Re-run
            </Button>
            <Button
              v-if="deskStore.desks.length > 1"
              variant="ghost"
              size="sm"
              class="h-6 px-1.5 text-[10px]"
              @click="rerunDeskMenuId = rerunDeskMenuId === block.id ? null : block.id"
              title="Re-run on another Desk"
            >
              ▾
            </Button>
            <div
              v-if="rerunDeskMenuId === block.id"
              class="absolute right-0 bottom-full mb-1 z-40 min-w-40 rounded-md border border-border bg-card p-1 shadow-lg"
            >
              <button
                v-for="d in deskStore.desks"
                :key="d.id"
                type="button"
                class="flex w-full items-center justify-between rounded px-2 py-1 text-left text-[11px] hover:bg-muted"
                @click="rerunDeskMenuId = null; emit('rerun', block.command, d.id)"
              >
                <span class="truncate">{{ d.name }}</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
