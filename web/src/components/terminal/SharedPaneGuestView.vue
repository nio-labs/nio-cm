<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import '@xterm/xterm/css/xterm.css'
import { useSettingsStore } from '../../stores/settingsStore'
import Badge from '../ui/Badge.vue'

const props = defineProps<{
  shareToken: string
}>()

const settingsStore = useSettingsStore()

const terminalEl = ref<HTMLElement | null>(null)
const appCanvasEl = ref<HTMLCanvasElement | null>(null)
const isAppShare = ref(false)
const title = ref('Shared Pane')
const readOnly = ref(true)
const statusText = ref('Connecting…')
const errorMsg = ref('')

let term: Terminal | null = null
let fitAddon: FitAddon | null = null
let socket: WebSocket | null = null
let reqId = 1

import { resolveDevServerPort } from '../../stores/deskStore'

function wsBaseUrl(): string {
  const loc = window.location
  if (loc.port === '5174') {
    return `ws://${loc.hostname}:${resolveDevServerPort()}/ws`
  }
  const proto = loc.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${proto}//${loc.host}/ws`
}

function apiBaseUrl(): string {
  const loc = window.location
  if (loc.port === '5174') {
    return `http://${loc.hostname}:${resolveDevServerPort()}`
  }
  return ''
}

onMounted(async () => {
  try {
    const infoRes = await fetch(
      `${apiBaseUrl()}/api/share/info?st=${encodeURIComponent(props.shareToken)}`
    )
    const info = await infoRes.json()
    if (!info?.ok) {
      errorMsg.value = info?.error || 'Share link is invalid or expired.'
      statusText.value = 'Disconnected'
      return
    }
    title.value = info.title || 'Shared Pane'
    readOnly.value = Boolean(info.read_only)
    const sessionId: string = info.session_id

    if (sessionId.startsWith('app:')) {
      isAppShare.value = true
      const wid = sessionId.slice(4)
      const base = wsBaseUrl().replace(/\/ws$/, '/ws/app-stream')
      const wsUrl = `${base}?window_id=${encodeURIComponent(wid)}&st=${encodeURIComponent(props.shareToken)}`
      socket = new WebSocket(wsUrl)
      socket.binaryType = 'arraybuffer'
      socket.onopen = () => {
        statusText.value = 'Live'
      }
      socket.onmessage = async (ev) => {
        if (ev.data instanceof ArrayBuffer && ev.data.byteLength > 9) {
          const buf = new Uint8Array(ev.data)
          if (buf[0] !== 0x01) return
          try {
            const bmp = await createImageBitmap(new Blob([buf.subarray(9)], { type: 'image/jpeg' }))
            if (appCanvasEl.value) {
              if (appCanvasEl.value.width !== bmp.width || appCanvasEl.value.height !== bmp.height) {
                appCanvasEl.value.width = bmp.width
                appCanvasEl.value.height = bmp.height
              }
              appCanvasEl.value.getContext('2d')?.drawImage(bmp, 0, 0)
            }
            bmp.close()
          } catch {}
        }
      }
      socket.onclose = () => {
        statusText.value = 'Disconnected'
      }
      return
    }

    if (!terminalEl.value) return
    const palette = settingsStore.getActiveTerminalPalette()
    term = new Terminal({
      cursorBlink: !readOnly.value,
      disableStdin: readOnly.value,
      fontSize: settingsStore.terminalFontSize,
      fontFamily: settingsStore.fontFamily,
      theme: palette,
      scrollback: 5000,
    })
    fitAddon = new FitAddon()
    term.loadAddon(fitAddon)
    term.open(terminalEl.value)
    fitAddon.fit()

    const wsUrl = `${wsBaseUrl()}?st=${encodeURIComponent(props.shareToken)}`
    socket = new WebSocket(wsUrl)

    socket.onopen = () => {
      statusText.value = 'Live'
      socket?.send(
        JSON.stringify({
          id: reqId++,
          command: 'pty_attach',
          args: { sessionId, from: 0 },
        })
      )
      if (!readOnly.value && term) {
        term.focus()
      }
    }

    socket.onmessage = (ev) => {
      try {
        const msg = JSON.parse(ev.data)
        if (msg.event === 'pty_output' && msg.payload?.sessionId === sessionId) {
          term?.write(msg.payload.data || '')
        } else if (msg.event === 'pty_exit' && msg.payload?.sessionId === sessionId) {
          term?.write(`\r\n\x1b[90m[Process exited with code ${msg.payload.code}]\x1b[0m\r\n`)
          statusText.value = 'Exited'
        }
      } catch (_) {}
    }

    socket.onclose = () => {
      statusText.value = 'Disconnected'
    }

    term.onData((data) => {
      if (readOnly.value || !socket || socket.readyState !== WebSocket.OPEN) return
      socket.send(
        JSON.stringify({
          id: reqId++,
          command: 'pty_write',
          args: { sessionId, data },
        })
      )
    })

    const onResize = () => fitAddon?.fit()
    window.addEventListener('resize', onResize)
    onUnmounted(() => window.removeEventListener('resize', onResize))
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to connect to shared pane.'
    statusText.value = 'Error'
  }
})

onUnmounted(() => {
  socket?.close()
  term?.dispose()
})
</script>

<template>
  <div class="h-dvh w-screen flex flex-col bg-background text-foreground overflow-hidden">
    <header class="h-10 px-4 border-b border-border bg-card flex items-center justify-between gap-3 shrink-0">
      <div class="flex items-center gap-2 min-w-0">
        <span class="text-xs font-semibold truncate">{{ title }}</span>
        <Badge variant="outline" class="text-[10px]">
          {{ readOnly ? 'View-Only' : 'Co-Pilot (Interactive)' }}
        </Badge>
      </div>
      <Badge
        :variant="statusText === 'Live' ? 'default' : 'secondary'"
        class="text-[10px]"
      >
        {{ statusText }}
      </Badge>
    </header>

    <div v-if="errorMsg" class="flex-1 flex items-center justify-center p-6">
      <div class="max-w-md rounded-xl border border-destructive/40 bg-destructive/10 p-5 text-center space-y-2">
        <p class="text-sm font-medium text-destructive">Share Session Unavailable</p>
        <p class="text-xs text-muted-foreground">{{ errorMsg }}</p>
      </div>
    </div>

    <div v-else-if="isAppShare" class="flex-1 relative min-h-0 bg-black flex items-center justify-center p-2">
      <canvas ref="appCanvasEl" class="max-w-full max-h-full object-contain" />
    </div>

    <div v-else class="flex-1 relative min-h-0 p-2">
      <div ref="terminalEl" class="w-full h-full"></div>
    </div>
  </div>
</template>
