import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { ref } from 'vue'
import { useTunnelStore } from './tunnelStore'

const sendCommandMock = vi.fn()

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    isConnected: () => ref(true),
    sendCommand: sendCommandMock,
  }),
}))

describe('useTunnelStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    sendCommandMock.mockReset()
  })

  it('refreshes, starts, finds, and stops port forwards', async () => {
    const store = useTunnelStore()

    sendCommandMock.mockResolvedValueOnce({
      forwards: [{ id: 'fwd_vps_3000_3000', desk_id: 'vps', remote_port: 3000, local_port: 3000 }],
    })
    await store.refreshForwards()
    expect(store.activeCount).toBe(1)
    expect(store.findForward('vps', 3000)?.local_port).toBe(3000)
    expect(store.forwardsForDesk('vps')).toHaveLength(1)

    sendCommandMock.mockResolvedValueOnce({
      forward: { id: 'fwd_vps_5173_5173', desk_id: 'vps', remote_port: 5173, local_port: 5173 },
    })
    await store.startForward({
      deskId: 'vps',
      remoteUrl: 'ws://10.0.0.5:1422/ws',
      remotePort: 5173,
      localPort: 5173,
    })
    expect(store.activeCount).toBe(2)

    sendCommandMock.mockResolvedValueOnce({ status: 'stopped' })
    await store.stopForward('fwd_vps_3000_3000')
    expect(store.activeCount).toBe(1)
    expect(store.findForward('vps', 3000)).toBeUndefined()
  })
})
