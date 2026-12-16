<script setup lang="ts">
import { computed, ref } from 'vue'
import { useMacroStore, type QuickMacro } from '../../stores/macroStore'
import { useGridStore } from '../../stores/gridStore'
import { useDeskStore, inferDeskRole } from '../../stores/deskStore'
import { useWebSocket } from '../../composables/useWebSocket'
import { detectDangerousCommand } from '../../composables/useCommandGuardrails'
import Button from '../ui/Button.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const macroStore = useMacroStore()
const gridStore = useGridStore()
const deskStore = useDeskStore()
const ws = useWebSocket()

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
)

const adding = ref(false)
const newLabel = ref('')
const newCommand = ref('')
const pendingConfirm = ref<{ macro: QuickMacro; title: string; role: string } | null>(null)

function executeMacro(m: QuickMacro) {
  const pane = focusedPane.value
  if (!pane || pane.kind === 'app-stream') return
  const payload = `${m.command}\r`
  ws.sendCommand(
    'pty_write',
    { sessionId: pane.sessionId, data: payload },
    pane.deskId || 'local'
  ).catch(() => {})

  if (gridStore.broadcastPaneIds.includes(pane.id)) {
    for (const peer of gridStore.activePanes) {
      if (
        peer.id !== pane.id &&
        peer.kind !== 'app-stream' &&
        gridStore.broadcastPaneIds.includes(peer.id)
      ) {
        ws.sendCommand(
          'pty_write',
          { sessionId: peer.sessionId, data: payload },
          peer.deskId || 'local'
        ).catch(() => {})
      }
    }
  }
}

function runMacro(m: QuickMacro) {
  const pane = focusedPane.value
  if (!pane || pane.kind === 'app-stream') return
  const role = inferDeskRole(deskStore.getDesk(pane.deskId || 'local'))
  const guarded = detectDangerousCommand(m.command, role)
  if (guarded) {
    pendingConfirm.value = { macro: m, title: guarded.title, role }
    return
  }
  executeMacro(m)
}

function confirmPendingMacro() {
  if (!pendingConfirm.value) return
  const target = pendingConfirm.value.macro
  pendingConfirm.value = null
  executeMacro(target)
}

function submitNewMacro() {
  if (macroStore.addMacro(newLabel.value, newCommand.value)) {
    newLabel.value = ''
    newCommand.value = ''
    adding.value = false
  }
}
</script>

<template>
  <div class="hidden sm:flex border-t border-border bg-card/85 px-3 py-1 flex-nowrap items-center gap-1.5 overflow-x-auto no-scrollbar text-[11px] shrink-0">
    <span class="text-[10px] font-semibold uppercase tracking-wider text-muted-foreground mr-1 shrink-0">Macros</span>

    <div
      v-for="m in macroStore.macros"
      :key="m.id"
      class="group inline-flex items-center rounded border border-border/70 bg-muted/30 hover:border-primary/50 shrink-0 whitespace-nowrap"
    >
      <button
        type="button"
        @click="runMacro(m)"
        :title="`Run '${m.command}' in focused pane`"
        class="px-2 py-0.5 font-mono text-[11px] text-foreground hover:text-primary transition-colors"
      >
        {{ m.label }}
      </button>
      <button
        type="button"
        @click="macroStore.removeMacro(m.id)"
        title="Remove macro"
        class="pr-1.5 text-[10px] text-muted-foreground hover:text-destructive opacity-0 group-hover:opacity-100 transition-opacity"
      >
        ×
      </button>
    </div>

    <template v-if="adding">
      <input
        v-model="newLabel"
        type="text"
        placeholder="Label"
        class="w-24 h-6 px-1.5 rounded border border-border bg-background text-[11px] outline-none focus:border-primary"
      />
      <input
        v-model="newCommand"
        type="text"
        placeholder="Command (e.g. cargo test)"
        @keydown.enter="submitNewMacro"
        class="w-44 h-6 px-1.5 rounded border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
      />
      <Button variant="default" size="sm" @click="submitNewMacro">Save</Button>
      <Button variant="ghost" size="sm" @click="adding = false">Cancel</Button>
    </template>
    <Button v-else variant="ghost" size="sm" @click="adding = true">+ Macro</Button>

    <div
      v-if="pendingConfirm"
      class="inline-flex items-center gap-1.5 rounded border border-amber-500/50 bg-amber-500/10 px-2 py-0.5 text-[10px] text-amber-300 shrink-0"
    >
      <span>[{{ pendingConfirm.title }}] Run on {{ pendingConfirm.role.toUpperCase() }}?</span>
      <Button variant="destructive" size="sm" class="h-5 px-1.5 text-[10px]" @click="confirmPendingMacro">Confirm</Button>
      <Button variant="ghost" size="sm" class="h-5 px-1.5 text-[10px]" @click="pendingConfirm = null">Cancel</Button>
    </div>

    <button
      type="button"
      @click="emit('close')"
      title="Hide Quick-Macro Bar"
      class="ml-auto text-muted-foreground hover:text-foreground px-1"
    >
      ✕
    </button>
  </div>
</template>
