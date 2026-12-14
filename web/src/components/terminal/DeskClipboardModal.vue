<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { ClipboardListIcon } from '@hugeicons/core-free-icons'

interface ClipboardItem {
  id: string
  content: string
  source_desk: string
  masked: boolean
  created_at_ms: number
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const ws = useWebSocket()

const selectedDeskId = ref('local')
const items = ref<ClipboardItem[]>([])
const newContent = ref('')
const maskSecrets = ref(true)
const syncAllDesks = ref(true)
const loading = ref(false)
const statusMsg = ref('')
const errorMsg = ref('')
const copiedId = ref<string | null>(null)

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0] || null
)

async function loadClipboard() {
  loading.value = true
  errorMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/clipboard'))
    const data = await res.json()
    if (!data?.ok) throw new Error(data?.error || 'Failed to load clipboard')
    items.value = Array.isArray(data.items) ? data.items : []
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to load clipboard'
  } finally {
    loading.value = false
  }
}

async function pushClipboard(text?: string) {
  const payloadText = (text ?? newContent.value).trim()
  if (!payloadText) return
  errorMsg.value = ''
  statusMsg.value = ''

  const targets = syncAllDesks.value ? deskStore.desks : [deskStore.getDesk(selectedDeskId.value)]
  const sourceName = deskStore.getDesk('local').hostname || deskStore.getDesk('local').name
  let okCount = 0

  for (const desk of targets) {
    try {
      const res = await fetch(deskStore.deskHttpUrl(desk.id, '/api/clipboard'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          content: payloadText,
          source_desk: sourceName,
          mask_secrets: maskSecrets.value,
        }),
      })
      const data = await res.json()
      if (data?.ok) okCount++
    } catch {}
  }

  if (okCount > 0) {
    if (!text) newContent.value = ''
    statusMsg.value = `Synced to ${okCount} desk(s).`
    await loadClipboard()
  } else {
    errorMsg.value = 'Failed to push clipboard item.'
  }
}

async function pushFromOsClipboard() {
  try {
    const text = await navigator.clipboard.readText()
    if (!text.trim()) {
      errorMsg.value = 'Your OS clipboard is empty.'
      return
    }
    await pushClipboard(text)
  } catch {
    errorMsg.value = 'Clipboard read permission denied — paste into the box below instead.'
  }
}

async function copyLocal(item: ClipboardItem) {
  try {
    await navigator.clipboard.writeText(item.content)
    copiedId.value = item.id
    setTimeout(() => {
      if (copiedId.value === item.id) copiedId.value = null
    }, 1500)
  } catch {}
}

async function pasteToFocusedPane(item: ClipboardItem) {
  const pane = focusedPane.value
  if (!pane?.sessionId) {
    errorMsg.value = 'No active pane to paste into.'
    return
  }
  try {
    await ws.sendCommand(
      'pty_write',
      { sessionId: pane.sessionId, data: item.content },
      pane.deskId || 'local'
    )
    gridStore.setFocused(pane.id)
    emit('close')
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to paste to pane'
  }
}

async function clearClipboard() {
  await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/clipboard'), { method: 'DELETE' }).catch(() => {})
  await loadClipboard()
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

onMounted(() => {
  void loadClipboard()
})
</script>

<template>
  <AppModal
    title="Cross-Desk Clipboard"
    description="Share logs, commands, and snippets between Local, remote Desks, and mobile."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="ClipboardListIcon" class="w-4 h-4" />
    </template>

    <div class="space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <select
            v-model="selectedDeskId"
            @change="loadClipboard"
            class="h-8 rounded-md border border-border bg-background px-2 text-xs outline-none focus:border-primary"
          >
            <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">{{ d.name }}</option>
          </select>
          <Button variant="outline" size="sm" @click="pushFromOsClipboard">Push OS Clipboard</Button>
        </div>

        <div class="flex items-center gap-3 text-[11px]">
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input v-model="maskSecrets" type="checkbox" class="accent-primary" />
            <span>Mask secrets</span>
          </label>
          <label v-if="deskStore.desks.length > 1" class="flex items-center gap-1.5 cursor-pointer">
            <input v-model="syncAllDesks" type="checkbox" class="accent-primary" />
            <span>Sync all desks</span>
          </label>
        </div>
      </div>

      <div class="space-y-2">
        <textarea
          v-model="newContent"
          rows="2"
          placeholder="Paste text or snippet to sync across desks..."
          class="w-full p-2 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
        ></textarea>
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] text-primary" v-if="statusMsg">{{ statusMsg }}</span>
          <span class="text-[11px] text-destructive" v-else-if="errorMsg">{{ errorMsg }}</span>
          <span v-else></span>
          <div class="flex items-center gap-1.5">
            <Button v-if="items.length > 0" variant="ghost" size="sm" @click="clearClipboard">Clear</Button>
            <Button variant="default" size="sm" :disabled="!newContent.trim()" @click="pushClipboard()">Sync Item</Button>
          </div>
        </div>
      </div>

      <div class="max-h-64 overflow-y-auto space-y-2 pr-0.5">
        <div v-if="loading" class="text-xs text-muted-foreground py-4 text-center">Loading clipboard…</div>
        <div v-else-if="items.length === 0" class="text-xs text-muted-foreground py-6 text-center">
          No synced clipboard items yet. Select text in any pane or push your OS clipboard above.
        </div>
        <div
          v-for="item in items"
          :key="item.id"
          class="rounded-lg border border-border/70 bg-muted/30 p-2.5 space-y-1.5"
        >
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-1.5 min-w-0">
              <Badge variant="outline" class="text-[9px]">{{ item.source_desk }}</Badge>
              <Badge v-if="item.masked" variant="secondary" class="text-[9px]">Masked</Badge>
              <span class="text-[10px] text-muted-foreground">{{ formatTime(item.created_at_ms) }}</span>
            </div>
            <div class="flex items-center gap-1 shrink-0">
              <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="copyLocal(item)">
                {{ copiedId === item.id ? 'Copied!' : 'Copy Local' }}
              </Button>
              <Button
                v-if="focusedPane"
                variant="outline"
                size="sm"
                class="h-6 text-[10px]"
                @click="pasteToFocusedPane(item)"
              >
                Paste to #{{ focusedPane.sequenceId || 1 }}
              </Button>
            </div>
          </div>
          <pre class="max-h-28 overflow-y-auto text-[11px] font-mono text-foreground/90 whitespace-pre-wrap break-words bg-background/60 rounded p-2 border border-border/40">{{ item.content }}</pre>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
