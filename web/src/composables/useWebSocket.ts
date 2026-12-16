import { ref, type Ref } from 'vue'
import type { WsReply, WsEvent } from '../types'
import { useDeskStore } from '../stores/deskStore'

interface DeskConnection {
  connected: Ref<boolean>
  connecting: Ref<boolean>
  latencyMs: Ref<number | null>
  socket: WebSocket | null
  reqId: number
  pendingRequests: Map<number, { resolve: (val: any) => void; reject: (err: any) => void }>
  eventListeners: Map<string, Set<(payload: any) => void>>
  reconnectTimer: ReturnType<typeof setTimeout> | null
  pingTimer: ReturnType<typeof setInterval> | null
  consecutiveFailures: number
}

const pool = new Map<string, DeskConnection>()

function getOrCreateConn(deskId = 'local'): DeskConnection {
  let conn = pool.get(deskId)
  if (!conn) {
    conn = {
      connected: ref(false),
      connecting: ref(false),
      latencyMs: ref(null),
      socket: null,
      reqId: 1,
      pendingRequests: new Map(),
      eventListeners: new Map(),
      reconnectTimer: null,
      pingTimer: null,
      consecutiveFailures: 0,
    }
    pool.set(deskId, conn)
  }
  return conn
}

function buildAuthenticatedWsUrl(deskId: string): string {
  const deskStore = useDeskStore()
  const desk = deskStore.getDesk(deskId)
  let url = desk.url
  if (desk.token) {
    try {
      const parsed = new URL(url)
      if (!parsed.searchParams.has('token')) {
        parsed.searchParams.set('token', desk.token)
      }
      url = parsed.toString()
    } catch {
      const sep = url.includes('?') ? '&' : '?'
      url = `${url}${sep}token=${encodeURIComponent(desk.token)}`
    }
  }
  return url
}

function connectDesk(deskId = 'local') {
  const conn = getOrCreateConn(deskId)
  if (conn.socket && (conn.socket.readyState === WebSocket.OPEN || conn.socket.readyState === WebSocket.CONNECTING)) {
    return
  }
  if (conn.reconnectTimer) {
    clearTimeout(conn.reconnectTimer)
    conn.reconnectTimer = null
  }

  conn.connecting.value = true
  const url = buildAuthenticatedWsUrl(deskId)
  console.log(`[NioCM] Connecting to Desk '${deskId}':`, url.replace(/token=[^&]+/, 'token=***'))

  try {
    const socket = new WebSocket(url)
    conn.socket = socket

    socket.onopen = () => {
      conn.connected.value = true
      conn.connecting.value = false
      conn.consecutiveFailures = 0
      console.log(`[NioCM] Desk '${deskId}' WebSocket connected`)
      void measureDeskLatency(deskId)
      if (conn.pingTimer) clearInterval(conn.pingTimer)
      conn.pingTimer = setInterval(() => {
        void measureDeskLatency(deskId)
      }, 15000)
      void sendDeskCommand('get_desk_info', {}, deskId)
        .then((info) => {
          if (info) {
            useDeskStore().updateDeskMetadata(deskId, info)
          }
        })
        .catch(() => {})
    }

    socket.onmessage = (event) => {
      try {
        const msg = JSON.parse(event.data)
        if ('id' in msg && msg.id !== 0) {
          const reply = msg as WsReply
          const pending = conn.pendingRequests.get(reply.id)
          if (pending) {
            conn.pendingRequests.delete(reply.id)
            if (reply.ok) {
              pending.resolve(reply.result)
            } else {
              pending.reject(new Error(reply.error || 'Request failed'))
            }
          }
        } else if ('event' in msg) {
          const ev = msg as WsEvent
          const handlers = conn.eventListeners.get(ev.event)
          if (handlers) {
            handlers.forEach((h) => h(ev.payload))
          }
        }
      } catch (e) {
        console.error(`[NioCM] Failed to parse incoming WebSocket message on '${deskId}'`, e)
      }
    }

    socket.onclose = () => {
      conn.connected.value = false
      conn.connecting.value = false
      conn.latencyMs.value = null
      conn.socket = null
      if (conn.pingTimer) {
        clearInterval(conn.pingTimer)
        conn.pingTimer = null
      }
      const deskStore = useDeskStore()
      const deskExists = deskId === 'local' || deskStore.hasRemoteDesk(deskId)
      if (!deskExists) return
      conn.consecutiveFailures += 1
      if (conn.consecutiveFailures >= 2 && deskStore.failoverToRelay(deskId)) {
        conn.consecutiveFailures = 0
        console.warn(`[NioCM] Desk '${deskId}' failing over to Relay URL...`)
      } else {
        console.warn(`[NioCM] Desk '${deskId}' disconnected. Reconnecting in 2000ms...`)
      }
      conn.reconnectTimer = setTimeout(() => connectDesk(deskId), 2000)
    }

    socket.onerror = (err) => {
      console.error(`[NioCM] Desk '${deskId}' WebSocket error`, err)
    }
  } catch {
    conn.connecting.value = false
    conn.reconnectTimer = setTimeout(() => connectDesk(deskId), 2500)
  }
}

function disconnectDesk(deskId: string) {
  const conn = pool.get(deskId)
  if (!conn) return
  if (conn.reconnectTimer) {
    clearTimeout(conn.reconnectTimer)
    conn.reconnectTimer = null
  }
  if (conn.pingTimer) {
    clearInterval(conn.pingTimer)
    conn.pingTimer = null
  }
  conn.socket?.close()
  conn.socket = null
  conn.connected.value = false
  conn.connecting.value = false
  conn.latencyMs.value = null
  pool.delete(deskId)
}

async function measureDeskLatency(deskId = 'local'): Promise<number | null> {
  const conn = getOrCreateConn(deskId)
  if (!conn.socket || conn.socket.readyState !== WebSocket.OPEN) {
    conn.latencyMs.value = null
    return null
  }
  const started = performance.now()
  try {
    await sendDeskCommand('ping', {}, deskId)
    const rtt = Math.max(1, Math.round(performance.now() - started))
    conn.latencyMs.value = rtt
    return rtt
  } catch {
    return null
  }
}

function sendDeskCommand<T = any>(
  command: string,
  args: Record<string, any> = {},
  deskId = 'local'
): Promise<T> {
  const conn = getOrCreateConn(deskId)
  return new Promise((resolve, reject) => {
    if (!conn.socket || conn.socket.readyState !== WebSocket.OPEN) {
      return reject(new Error(`Desk '${deskId}' WebSocket not connected`))
    }

    const id = conn.reqId++
    conn.pendingRequests.set(id, { resolve, reject })

    setTimeout(() => {
      if (conn.pendingRequests.has(id)) {
        conn.pendingRequests.delete(id)
        reject(new Error(`Command '${command}' timed out on '${deskId}'`))
      }
    }, 30000)

    conn.socket.send(JSON.stringify({ id, command, args }))
  })
}

function onDeskEvent(event: string, handler: (payload: any) => void, deskId = 'local') {
  const conn = getOrCreateConn(deskId)
  if (!conn.eventListeners.has(event)) {
    conn.eventListeners.set(event, new Set())
  }
  conn.eventListeners.get(event)!.add(handler)

  return () => {
    conn.eventListeners.get(event)?.delete(handler)
  }
}

export function useWebSocket() {
  const localConn = getOrCreateConn('local')
  return {
    connected: localConn.connected,
    connecting: localConn.connecting,
    isConnected: (deskId = 'local') => getOrCreateConn(deskId).connected,
    isConnecting: (deskId = 'local') => getOrCreateConn(deskId).connecting,
    latencyMs: (deskId = 'local') => getOrCreateConn(deskId).latencyMs,
    connect: connectDesk,
    disconnect: disconnectDesk,
    sendCommand: sendDeskCommand,
    onEvent: onDeskEvent,
  }
}
