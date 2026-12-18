<script setup lang="ts">
import { ref } from 'vue'
import { encodeTouchKey, type TouchKeyId } from '../../composables/useMobileTouchKeys'

const props = defineProps<{
  hasSession: boolean
  paneCount: number
}>()

const emit = defineEmits<{
  (e: 'send-key', seq: string): void
  (e: 'paste-clipboard'): void
  (e: 'focus-terminal'): void
  (e: 'switch-pane', delta: -1 | 1): void
}>()

const ctrlActive = ref(false)

interface KeyButton {
  id: TouchKeyId
  label: string
  title: string
  accent?: boolean
}

const PRIMARY_KEYS: KeyButton[] = [
  { id: 'esc', label: 'Esc', title: 'Escape' },
  { id: 'tab', label: 'Tab', title: 'Tab' },
  { id: 'ctrl_c', label: '^C', title: 'Interrupt (Ctrl+C)', accent: true },
  { id: 'up', label: '↑', title: 'Arrow Up' },
  { id: 'down', label: '↓', title: 'Arrow Down' },
  { id: 'left', label: '←', title: 'Arrow Left' },
  { id: 'right', label: '→', title: 'Arrow Right' },
  { id: 'pipe', label: '|', title: 'Pipe' },
  { id: 'slash', label: '/', title: 'Slash' },
  { id: 'tilde', label: '~', title: 'Tilde' },
  { id: 'dash', label: '-', title: 'Dash' },
  { id: 'enter', label: '↵', title: 'Enter' },
]

const CTRL_CHIPS: KeyButton[] = [
  { id: 'c', label: '^C', title: 'Ctrl+C (Interrupt)' },
  { id: 'd', label: '^D', title: 'Ctrl+D (EOF)' },
  { id: 'z', label: '^Z', title: 'Ctrl+Z (Suspend)' },
  { id: 'l', label: '^L', title: 'Ctrl+L (Clear)' },
  { id: 'r', label: '^R', title: 'Ctrl+R (History Search)' },
  { id: 'a', label: '^A', title: 'Ctrl+A (Line Start)' },
  { id: 'e', label: '^E', title: 'Ctrl+E (Line End)' },
]

function triggerKey(key: TouchKeyId) {
  if (!props.hasSession) return
  const seq = encodeTouchKey(key, ctrlActive.value)
  if (!seq) return
  emit('send-key', seq)
  if (ctrlActive.value) {
    ctrlActive.value = false
  }
}
</script>

<template>
  <div
    class="shrink-0 flex flex-col gap-1 rounded-lg border border-border bg-card/95 backdrop-blur-sm px-1.5 pt-1.5 pb-[max(0.375rem,env(safe-area-inset-bottom))] select-none touch-manipulation"
  >
    <!-- Sticky Ctrl Quick-Combo Strip -->
    <div v-if="ctrlActive" class="flex items-center gap-1 overflow-x-auto no-scrollbar">
      <span class="text-[10px] font-semibold uppercase tracking-wider text-primary px-1 shrink-0">
        Ctrl+
      </span>
      <button
        v-for="chip in CTRL_CHIPS"
        :key="chip.id"
        type="button"
        :disabled="!hasSession"
        :title="chip.title"
        @pointerdown.prevent="triggerKey(chip.id)"
        class="px-2.5 py-1 rounded-md text-[11px] font-mono font-semibold border border-primary/40 bg-primary/10 text-primary active:scale-95 disabled:opacity-40 shrink-0"
      >
        {{ chip.label }}
      </button>
    </div>

    <!-- Primary Touch Accessory Bar -->
    <div class="flex items-start gap-1">
      <button
        type="button"
        :disabled="!hasSession"
        title="Sticky Ctrl modifier"
        @pointerdown.prevent="ctrlActive = !ctrlActive"
        class="h-8 inline-flex items-center justify-center px-2.5 rounded-md text-[11px] font-mono font-semibold border transition-colors active:scale-95 disabled:opacity-40 shrink-0"
        :class="
          ctrlActive
            ? 'bg-primary text-primary-foreground border-primary shadow-xs'
            : 'bg-muted/60 text-foreground border-border'
        "
      >
        Ctrl
      </button>

      <div class="flex-1 flex items-center gap-1 overflow-x-auto no-scrollbar">
        <button
          v-for="btn in PRIMARY_KEYS"
          :key="btn.id"
          type="button"
          :disabled="!hasSession"
          :title="btn.title"
          @pointerdown.prevent="triggerKey(btn.id)"
          class="h-8 inline-flex items-center justify-center min-w-[2.1rem] px-2 rounded-md text-[12px] font-mono font-medium border transition-colors active:scale-95 disabled:opacity-40 shrink-0"
          :class="
            btn.accent
              ? 'bg-amber-500/10 text-amber-600 dark:text-amber-400 border-amber-500/30'
              : 'bg-background text-foreground border-border hover:bg-muted/60'
          "
        >
          {{ btn.label }}
        </button>

        <button
          type="button"
          :disabled="!hasSession"
          title="Paste from clipboard"
          @pointerdown.prevent="emit('paste-clipboard')"
          class="h-8 inline-flex items-center justify-center px-2.5 rounded-md text-[11px] font-medium border border-border bg-background text-foreground active:scale-95 disabled:opacity-40 shrink-0"
        >
          Paste
        </button>
      </div>

      <div class="flex items-center gap-1 shrink-0 pl-1 border-l border-border">
        <template v-if="paneCount > 1">
          <button
            type="button"
            title="Previous Pane"
            @pointerdown.prevent="emit('switch-pane', -1)"
            class="h-8 inline-flex items-center justify-center px-2 rounded-md text-[12px] font-semibold border border-border bg-background text-foreground active:scale-95"
          >
            ‹
          </button>
          <button
            type="button"
            title="Next Pane"
            @pointerdown.prevent="emit('switch-pane', 1)"
            class="h-8 inline-flex items-center justify-center px-2 rounded-md text-[12px] font-semibold border border-border bg-background text-foreground active:scale-95"
          >
            ›
          </button>
        </template>
        <button
          type="button"
          title="Focus Terminal Keyboard"
          @pointerdown.prevent="emit('focus-terminal')"
          class="h-8 inline-flex items-center justify-center px-2 rounded-md text-[12px] border border-border bg-muted/60 text-foreground active:scale-95"
        >
          ⌨
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.no-scrollbar {
  scrollbar-width: none;
  -ms-overflow-style: none;
}
.no-scrollbar::-webkit-scrollbar {
  display: none;
}
</style>
