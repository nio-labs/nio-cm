import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useWebSocket } from './useWebSocket'

class MockWebSocket {
  static CONNECTING = 0
  static OPEN = 1
  static CLOSING = 2
  static CLOSED = 3

  readyState = MockWebSocket.CONNECTING
  url: string
  sent: string[] = []
  onopen: (() => void) | null = null
  onmessage: ((ev: { data: string }) => void) | null = null
  onclose: (() => void) | null = null
  onerror: ((err: unknown) => void) | null = null

  constructor(url: string) {
    this.url = url
    MockWebSocket.instances.push(this)
  }

  send(data: string) {
    this.sent.push(data)
  }

  close() {
    this.readyState = MockWebSocket.CLOSED
  }

  triggerOpen() {
    this.readyState = MockWebSocket.OPEN
    this.onopen?.()
  }

  triggerMessage(payload: unknown) {
    this.onmessage?.({ data: JSON.stringify(payload) })
  }

  static instances: MockWebSocket[] = []
}

describe('useWebSocket', () => {
  const originalWs = globalThis.WebSocket

  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    MockWebSocket.instances = []
    ;(globalThis as any).WebSocket = MockWebSocket
  })

  afterEach(() => {
    useWebSocket().disconnect('local')
    ;(globalThis as any).WebSocket = originalWs
  })

  it('connects, sends commands, resolves replies, and dispatches events', async () => {
    const ws = useWebSocket()
    ws.connect('local')

    expect(MockWebSocket.instances.length).toBe(1)
    const sock = MockWebSocket.instances[0]
    sock.triggerOpen()
    expect(ws.connected.value).toBe(true)

    // First message is automatic ping, second is get_desk_info
    const pingAutoReq = JSON.parse(sock.sent[0])
    expect(pingAutoReq.command).toBe('ping')
    sock.triggerMessage({ id: pingAutoReq.id, ok: true, result: { pong: true } })

    const infoReq = JSON.parse(sock.sent[1])
    expect(infoReq.command).toBe('get_desk_info')
    sock.triggerMessage({ id: infoReq.id, ok: true, result: null })

    // Send an explicit command and resolve it
    const cmdPromise = ws.sendCommand<{ pong: boolean }>('ping', { x: 1 }, 'local')
    const pingReq = JSON.parse(sock.sent[2])
    expect(pingReq.command).toBe('ping')
    expect(pingReq.args).toEqual({ x: 1 })
    sock.triggerMessage({ id: pingReq.id, ok: true, result: { pong: true } })
    await expect(cmdPromise).resolves.toEqual({ pong: true })
    expect(ws.latencyMs('local').value).toBeTypeOf('number')

    // Subscribe to event and unsubscribe
    const received: unknown[] = []
    const off = ws.onEvent('pty_output', (p) => received.push(p), 'local')
    sock.triggerMessage({ event: 'pty_output', payload: { data: 'hi' } })
    expect(received).toEqual([{ data: 'hi' }])

    off()
    sock.triggerMessage({ event: 'pty_output', payload: { data: 'ignored' } })
    expect(received).toEqual([{ data: 'hi' }])
  })
})
