<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useVoicePrompt, mergeTranscript } from '../../composables/useVoicePrompt'
import { useGridStore } from '../../stores/gridStore'
import { useDeskStore } from '../../stores/deskStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const voice = useVoicePrompt()
const gridStore = useGridStore()
const deskStore = useDeskStore()
const ws = useWebSocket()

const selectedPaneId = ref<string>(
  gridStore.focusedPaneId || gridStore.activePanes[0]?.id || ''
)
const sending = ref(false)
const sendError = ref('')

const targetPane = computed(() =>
  gridStore.activePanes.find((p) => p.id === selectedPaneId.value) || null
)

const previewText = computed(() =>
  mergeTranscript(voice.transcript.value, voice.interimTranscript.value)
)

onMounted(() => {
  if (voice.supported.value) {
    voice.start()
  }
})

onUnmounted(() => {
  voice.stop()
})

async function sendToPane(execute: boolean) {
  sendError.value = ''
  const text = previewText.value.trim()
  if (!text) return
  if (!targetPane.value) {
    sendError.value = 'No active terminal pane selected.'
    return
  }
  sending.value = true
  voice.stop()
  try {
    const deskId = targetPane.value.deskId || 'local'
    const data = execute ? `${text}\r` : text
    await ws.sendCommand('pty_write', { sessionId: targetPane.value.sessionId, data }, deskId)
    gridStore.setFocused(targetPane.value.id)
    voice.reset()
    emit('close')
  } catch (e: unknown) {
    sendError.value = e instanceof Error ? e.message : String(e)
  } finally {
    sending.value = false
  }
}
</script>

<template>
  <AppModal
    title="Push-to-Talk Prompt Bar (Ctrl+Space)"
    description="Speak or type a prompt and send it directly to the active agent or terminal pane."
    maxWidth="2xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Button
            size="sm"
            :variant="voice.listening.value ? 'destructive' : 'default'"
            class="h-8 text-xs"
            @click="voice.toggle()"
          >
            {{ voice.listening.value ? 'Stop Listening ■' : 'Start Mic 🎙' }}
          </Button>
          <Badge
            variant="outline"
            class="text-[10px]"
            :class="voice.listening.value ? 'border-rose-500/50 text-rose-500' : 'text-muted-foreground'"
          >
            {{ voice.listening.value ? 'Listening...' : voice.supported.value ? 'Mic Idle' : 'Text Fallback' }}
          </Badge>
          <select
            v-model="voice.language.value"
            class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            title="Speech language"
          >
            <option value="en-US">en-US</option>
            <option value="en-GB">en-GB</option>
            <option value="ja-JP">ja-JP</option>
            <option value="zh-CN">zh-CN</option>
          </select>
        </div>

        <select
          v-model="selectedPaneId"
          class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground max-w-[240px]"
          title="Target pane"
        >
          <option v-if="gridStore.activePanes.length === 0" value="">No active panes</option>
          <option v-for="p in gridStore.activePanes" :key="p.id" :value="p.id">
            {{ p.title }} ({{ deskStore.deskLabel(p.deskId || 'local') }})
          </option>
        </select>
      </div>

      <textarea
        v-model="voice.transcript.value"
        rows="4"
        placeholder="Speak into your microphone or type your prompt here..."
        class="w-full rounded-md border border-border bg-background p-2.5 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary"
        @keydown.ctrl.enter.prevent="sendToPane(true)"
        @keydown.meta.enter.prevent="sendToPane(true)"
      />

      <p v-if="voice.interimTranscript.value" class="text-[11px] italic text-muted-foreground">
        Hearing: {{ voice.interimTranscript.value }}
      </p>
      <p v-if="voice.error.value || sendError" class="text-[11px] text-destructive">
        {{ sendError || voice.error.value }}
      </p>

      <div class="flex items-center justify-between gap-2">
        <Button variant="ghost" size="sm" class="h-8 text-xs" @click="voice.reset()">
          Clear
        </Button>
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            class="h-8 text-xs"
            :disabled="sending || !previewText.trim() || !targetPane"
            @click="sendToPane(false)"
          >
            Insert Only
          </Button>
          <Button
            size="sm"
            class="h-8 text-xs"
            :disabled="sending || !previewText.trim() || !targetPane"
            @click="sendToPane(true)"
          >
            {{ sending ? 'Sending...' : 'Send & Run (Ctrl+Enter)' }}
          </Button>
        </div>
      </div>
    </div>
  </AppModal>
</template>
