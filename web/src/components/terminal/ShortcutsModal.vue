<script setup lang="ts">
import { computed, ref } from 'vue'
import { formatKeyEventCombo, useKeybindings } from '../../composables/useKeybindings'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const { bindings, updateBinding, resetAll } = useKeybindings()
const query = ref('')
const recordingId = ref<string | null>(null)

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return bindings.value
  return bindings.value.filter(
    (b) =>
      b.label.toLowerCase().includes(q) ||
      b.category.toLowerCase().includes(q) ||
      b.combo.toLowerCase().includes(q)
  )
})

function handleRecordKey(id: string, e: KeyboardEvent) {
  e.preventDefault()
  e.stopPropagation()
  if (e.key === 'Escape') {
    recordingId.value = null
    return
  }
  const combo = formatKeyEventCombo(e)
  if (combo && !['Ctrl', 'Alt', 'Shift'].includes(combo)) {
    updateBinding(id, combo)
    recordingId.value = null
  }
}
</script>

<template>
  <AppModal
    title="Keyboard Shortcuts & Keybindings (Ctrl+/)"
    subtitle="Search shortcuts or click Remap on editable modal bindings"
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <div class="space-y-3 text-xs">
      <div class="flex items-center gap-2">
        <input
          v-model="query"
          type="text"
          placeholder="Filter shortcuts (e.g. pane, search, Ctrl)…"
          class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
        />
        <Button variant="outline" size="sm" @click="resetAll">Reset Defaults</Button>
      </div>

      <div class="max-h-80 overflow-y-auto space-y-1.5">
        <div
          v-for="b in filtered"
          :key="b.id"
          class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/20 px-2.5 py-1.5"
        >
          <div class="min-w-0">
            <div class="font-medium text-foreground">{{ b.label }}</div>
            <div class="text-[10px] text-muted-foreground">{{ b.category }}</div>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <Badge variant="outline" class="font-mono text-[11px]">{{ b.combo }}</Badge>
            <template v-if="b.editable">
              <input
                v-if="recordingId === b.id"
                type="text"
                readonly
                autofocus
                value="Press keys…"
                @keydown="handleRecordKey(b.id, $event)"
                @blur="recordingId = null"
                class="w-24 h-6 px-1.5 rounded border border-primary bg-background text-center font-mono text-[10px] outline-none"
              />
              <Button v-else variant="ghost" size="sm" @click="recordingId = b.id">Remap</Button>
            </template>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
