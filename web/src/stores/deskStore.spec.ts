import { describe, it, expect, beforeEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import {
  inferDeskRole,
  inferDeskTransport,
  normalizeDeskWsUrl,
  useDeskStore,
} from './deskStore'

describe('deskStore helpers', () => {
  it('normalizes http/https/bare hosts to ws/wss /ws URLs', () => {
    expect(normalizeDeskWsUrl('http://192.168.1.10:1422')).toBe('ws://192.168.1.10:1422/ws')
    expect(normalizeDeskWsUrl('https://my-desk.ts.net')).toBe('wss://my-desk.ts.net/ws')
    expect(normalizeDeskWsUrl('10.0.0.5:1422')).toBe('ws://10.0.0.5:1422/ws')
    expect(normalizeDeskWsUrl('wss://example.com/custom')).toBe('wss://example.com/custom')
  })

  it('infers desk transport from URL', () => {
    expect(inferDeskTransport('wss://box.tail123.ts.net/ws')).toBe('tailscale')
    expect(inferDeskTransport('ws://100.64.0.1:1422/ws')).toBe('tailscale')
    expect(inferDeskTransport('wss://demo.trycloudflare.com/ws')).toBe('cloudflared')
    expect(inferDeskTransport('wss://app.up.railway.app/ws')).toBe('railway')
    expect(inferDeskTransport('ws://127.0.0.1:1422/ws')).toBe('local')
    expect(inferDeskTransport('ws://192.168.1.42:1422/ws')).toBe('lan')
  })

  it('infers desk role from name/alias and respects explicit role', () => {
    expect(inferDeskRole({ name: 'Local', isLocal: true })).toBe('local')
    expect(inferDeskRole({ name: 'AWS Prod API', alias: 'prod' })).toBe('prod')
    expect(inferDeskRole({ name: 'QA Staging Box' })).toBe('staging')
    expect(inferDeskRole({ name: 'Safe Sandbox' })).toBe('sandbox')
    expect(inferDeskRole({ name: 'MacBook M1' })).toBe('dev')
    expect(inferDeskRole({ name: 'MacBook M1', role: 'prod' })).toBe('prod')
  })
})

describe('useDeskStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('returns local desk by default and builds HTTP URLs', () => {
    const store = useDeskStore()
    const local = store.getDesk('local')
    expect(local.isLocal).toBe(true)
    expect(store.deskLabel('missing-id')).toBe('Local')
    expect(store.deskHttpUrl('local', '/api/desk/info')).toMatch(/^https?:\/\/.+\/api\/desk\/info$/)

    store.setDeskRole('local', 'prod')
    expect(store.getDesk('local').role).toBe('prod')
  })

  it('picks up cached local token into localDesk HTTP URLs', () => {
    sessionStorage.setItem('niocm_local_token', 'tok_qr_123')
    setActivePinia(createPinia())
    const store = useDeskStore()
    expect(store.getDesk('local').token).toBe('tok_qr_123')
    expect(store.deskHttpUrl('local', '/api/diagnostics')).toContain('token=tok_qr_123')
    sessionStorage.removeItem('niocm_local_token')
  })

  it('fails over from primary LAN url to relayUrl when primary is unreachable', () => {
    const store = useDeskStore()
    const d = store.addDesk({
      name: 'Studio',
      url: 'ws://192.168.1.50:1422/ws',
    })
    d.relayUrl = 'wss://studio-abc.trycloudflare.com/ws'
    const switched = store.failoverToRelay(d.id)
    expect(switched).toBe(true)
    expect(d.url).toBe('wss://studio-abc.trycloudflare.com/ws')
    expect(d.transport).toBe('cloudflared')
  })
})
