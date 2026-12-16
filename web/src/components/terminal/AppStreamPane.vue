<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import type { TerminalPane } from '../../types'
import { useGridStore } from '../../stores/gridStore'
import { useDeskStore } from '../../stores/deskStore'
import { useAppsStore } from '../../stores/appsStore'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const props = defineProps<{
  pane: TerminalPane
  index: number
}>()

const gridStore = useGridStore()
const deskStore = useDeskStore()
const appsStore = useAppsStore()

const canvasEl = ref<HTMLCanvasElement | null>(null)
const containerEl = ref<HTMLDivElement | null>(null)
const connected = ref(false)
const allowInput = ref(!props.pane.appStream?.viewOnly)
const statusText = ref('Connecting app stream...')
const frameFps = ref(0)
const shareNotice = ref('')

let socket: WebSocket | null = null
let resizeObserver: ResizeObserver | null = null
let frameCount = 0
let fpsTimer: ReturnType<typeof setInterval> | null = null
let resizeDebounce: ReturnType<typeof setTimeout> | null = null

const isFocused = computed(() => gridStore.focusedPaneId === props.pane.id)
const meta = computed(() => props.pane.appStream)
const deskTintClass = computed(() => {
  const role = deskStore.getDesk(meta.value?.deskId || 'local').role
  if (role === 'prod') return 'border-red-500/50'
  if (role === 'staging') return 'border-amber-500/50'
  if (role === 'sandbox') return 'border-purple-500/50'
  return ''
})

function buildStreamWsUrl(): string {
  const m = meta.value
  if (!m) return ''
  const desk = deskStore.getDesk(m.deskId)
  const base = new URL(desk.url)
  base.pathname = '/ws/app-stream'
  base.searchParams.set('window_id', m.windowId)
  if (desk.token) {
    base.searchParams.set('token', desk.token)
  }
  return base.toString()
}

function connectStream() {
  const url = buildStreamWsUrl()
  if (!url) {
    statusText.value = 'Missing window metadata'
    return
  }
  statusText.value = 'Connecting...'
  socket = new WebSocket(url)
  socket.binaryType = 'arraybuffer'

  socket.onopen = () => {
    connected.value = true
    statusText.value = 'Live'
    sendViewportSize()
  }

  socket.onmessage = async (ev) => {
    if (typeof ev.data === 'string') {
      try {
        const msg = JSON.parse(ev.data)
        if (msg.type === 'meta') {
          allowInput.value = Boolean(msg.allow_input)
        } else if (msg.type === 'window_closed') {
          statusText.value = 'Remote window closed'
          connected.value = false
        }
      } catch {}
      return
    }
    if (ev.data instanceof ArrayBuffer && ev.data.byteLength > 9) {
      const buf = new Uint8Array(ev.data)
      if (buf[0] !== 0x01) return
      const jpgBlob = new Blob([buf.subarray(9)], { type: 'image/jpeg' })
      try {
        const bmp = await createImageBitmap(jpgBlob)
        const canvas = canvasEl.value
        if (canvas) {
          if (canvas.width !== bmp.width || canvas.height !== bmp.height) {
            canvas.width = bmp.width
            canvas.height = bmp.height
          }
          const ctx = canvas.getContext('2d')
          ctx?.drawImage(bmp, 0, 0)
        }
        bmp.close()
        frameCount++
      } catch {}
    }
  }

  socket.onclose = () => {
    connected.value = false
    if (statusText.value === 'Live' || statusText.value === 'Connecting...') {
      statusText.value = 'Disconnected'
    }
  }
}

function sendViewportSize() {
  if (!socket || socket.readyState !== WebSocket.OPEN || !containerEl.value) return
  const rect = containerEl.value.getBoundingClientRect()
  if (rect.width < 100 || rect.height < 100) return
  socket.send(
    JSON.stringify({
      type: 'resize_viewport',
      width: Math.round(rect.width),
      height: Math.round(rect.height),
    })
  )
}

function normalizedCoords(ev: MouseEvent | PointerEvent | WheelEvent): { x: number; y: number } {
  const canvas = canvasEl.value
  if (!canvas) return { x: 0.5, y: 0.5 }
  const rect = canvas.getBoundingClientRect()
  const x = rect.width > 0 ? Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width)) : 0.5
  const y = rect.height > 0 ? Math.max(0, Math.min(1, (ev.clientY - rect.top) / rect.height)) : 0.5
  return { x, y }
}

function sendMouse(action: string, ev: MouseEvent | WheelEvent) {
  if (!allowInput.value || !socket || socket.readyState !== WebSocket.OPEN) return
  const { x, y } = normalizedCoords(ev)
  socket.send(
    JSON.stringify({
      type: 'mouse',
      action,
      x,
      y,
      button: ev.button === 2 ? 'right' : 'left',
      deltaY: 'deltaY' in ev ? Math.round(ev.deltaY) : 0,
    })
  )
}

function handleKeyDown(ev: KeyboardEvent) {
  if (ev.altKey) return // Preserve Alt+Arrow spatial navigation
  if (!allowInput.value || !socket || socket.readyState !== WebSocket.OPEN) return
  ev.preventDefault()
  socket.send(
    JSON.stringify({
      type: 'key',
      action: 'down',
      key: ev.key,
      ctrl: ev.ctrlKey,
      alt: ev.altKey,
      shift: ev.shiftKey,
      meta: ev.metaKey,
    })
  )
}

function handleFocus() {
  gridStore.setFocused(props.pane.id)
  canvasEl.value?.focus()
}

async function handleCloseWindowAndPane() {
  if (meta.value && allowInput.value) {
    await appsStore
      .controlWindow(meta.value.deskId, meta.value.windowId, 'close')
      .catch(() => {})
  }
  gridStore.closePane(props.pane.id)
}

async function handleShareApp() {
  if (!meta.value) return
  shareNotice.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(meta.value.deskId, '/api/shares'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        session_id: `app:${meta.value.windowId}`,
        title: `${meta.value.appName} (${meta.value.title})`,
        read_only: !allowInput.value,
        ttl_minutes: 60,
      }),
    })
    const data = await res.json()
    if (data?.ok && data.share?.token) {
      const shareUrl = `${window.location.origin}/?share=${encodeURIComponent(data.share.token)}`
      await navigator.clipboard?.writeText(shareUrl).catch(() => {})
      shareNotice.value = 'Copied Share Link!'
      setTimeout(() => {
        shareNotice.value = ''
      }, 2500)
    }
  } catch {}
}

async function handleFileDrop(ev: DragEvent) {
  const file = ev.dataTransfer?.files?.[0]
  if (!file || !meta.value) return
  try {
    const form = new FormData()
    form.append('file', file)
    const res = await fetch(deskStore.deskHttpUrl(meta.value.deskId, '/api/files'), {
      method: 'POST',
      body: form,
    })
    const data = await res.json()
    if (data?.ok) {
      shareNotice.value = `Uploaded ${file.name}`
      setTimeout(() => {
        shareNotice.value = ''
      }, 3000)
    }
  } catch {}
}

async function handleAiSnapshot() {
  if (!meta.value) return
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        meta.value.deskId,
        `/api/apps/windows/${encodeURIComponent(meta.value.windowId)}/snapshot`
      )
    )
    const data = await res.json()
    if (data?.ok) {
      window.dispatchEvent(
        new CustomEvent('nio:open-handoff', {
          detail: {
            sourceTitle: `App Snapshot: ${meta.value.appName}`,
            sourceDeskId: meta.value.deskId,
            summary: `Captured GUI window "${meta.value.title}" (${data.width}x${data.height}) at ${data.path}`,
          },
        })
      )
    }
  } catch {}
}

onMounted(() => {
  connectStream()
  fpsTimer = setInterval(() => {
    frameFps.value = frameCount
    frameCount = 0
  }, 1000)
  if (containerEl.value) {
    resizeObserver = new ResizeObserver(() => {
      if (resizeDebounce) clearTimeout(resizeDebounce)
      resizeDebounce = setTimeout(() => sendViewportSize(), 350)
    })
    resizeObserver.observe(containerEl.value)
  }
})

onUnmounted(() => {
  if (fpsTimer) clearInterval(fpsTimer)
  if (resizeDebounce) clearTimeout(resizeDebounce)
  resizeObserver?.disconnect()
  socket?.close()
})
</script>

<template>
  <div
    :data-pane-index="index"
    @pointerdown="handleFocus"
    class="flex flex-col rounded-lg border bg-card overflow-hidden transition-colors h-full min-h-0"
    :class="[
      deskTintClass,
      isFocused ? 'ring-1 ring-primary border-primary/70' : 'border-border/80',
    ]"
  >
    <!-- Header -->
    <div class="flex items-center justify-between gap-2 px-2.5 py-1.5 border-b border-border/60 bg-secondary/40 text-[11px] shrink-0">
      <div class="flex items-center gap-2 min-w-0">
        <span
          class="w-2 h-2 rounded-full shrink-0"
          :class="connected ? 'bg-emerald-500' : 'bg-amber-500'"
        />
        <span class="font-medium text-foreground truncate">
          {{ meta?.title || pane.title }}
        </span>
        <Badge variant="outline" class="text-[9px] shrink-0">
          {{ deskStore.deskLabel(meta?.deskId) }}
        </Badge>
        <Badge v-if="!allowInput" variant="secondary" class="text-[9px] shrink-0">
          View-only
        </Badge>
        <span class="text-[10px] font-mono text-muted-foreground shrink-0">
          {{ connected ? `${frameFps} fps` : statusText }}
        </span>
      </div>

      <div class="flex items-center gap-1 shrink-0">
        <span v-if="shareNotice" class="text-[10px] text-emerald-500 mr-1">{{ shareNotice }}</span>
        <Button variant="ghost" size="sm" @click="handleAiSnapshot" title="Capture snapshot for AI / Nio Rhino">
          AI Snap
        </Button>
        <Button variant="ghost" size="sm" @click="handleShareApp" title="Copy single-app /share link">
          Share
        </Button>
        <Button variant="ghost" size="sm" @click="sendViewportSize" title="Fit remote window to pane">
          Fit
        </Button>
        <Button variant="ghost" size="sm" @click="gridStore.closePane(pane.id)" title="Disconnect stream">
          Detach
        </Button>
        <Button
          v-if="allowInput"
          variant="ghost"
          size="sm"
          @click="handleCloseWindowAndPane"
          title="Close remote window & pane"
        >
          ×
        </Button>
      </div>
    </div>

    <!-- Stream Canvas (supports Drag-Drop File Upload Bridge) -->
    <div
      ref="containerEl"
      @dragover.prevent
      @drop.prevent="handleFileDrop"
      class="relative flex-1 min-h-0 bg-black flex items-center justify-center overflow-hidden"
    >
      <canvas
        ref="canvasEl"
        tabindex="0"
        class="max-w-full max-h-full object-contain outline-none cursor-crosshair"
        @mousedown="sendMouse('down', $event)"
        @mouseup="sendMouse('up', $event)"
        @wheel.prevent="sendMouse('wheel', $event)"
        @contextmenu.prevent
        @keydown="handleKeyDown"
      />
      <div
        v-if="!connected"
        class="absolute inset-0 flex flex-col items-center justify-center gap-2 bg-background/70 text-xs text-muted-foreground"
      >
        <span>{{ statusText }}</span>
        <Button variant="outline" size="sm" @click="connectStream">Reconnect</Button>
      </div>
    </div>
  </div>
</template>
