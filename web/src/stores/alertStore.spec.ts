import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useAlertStore } from './alertStore'

const sendCommandMock = vi.fn().mockResolvedValue({ status: 'sent' })

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: sendCommandMock,
  }),
}))

describe('useAlertStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    sendCommandMock.mockClear()
  })

  it('dispatches webhook when an enabled pane transition occurs and deduplicates repeats', async () => {
    const store = useAlertStore()
    store.config.webhookEnabled = true
    store.config.webhookFormat = 'discord'
    store.config.webhookUrl = 'https://discord.com/api/webhooks/test'
    store.config.events.needs_input = true

    await store.notifyPaneTransition({
      paneId: 'p1',
      paneTitle: 'Claude',
      deskName: 'local',
      prevStatus: 'running',
      nextStatus: 'needs_input',
    })

    expect(sendCommandMock).toHaveBeenCalledTimes(1)
    expect(sendCommandMock).toHaveBeenCalledWith(
      'send_alert_webhook',
      expect.objectContaining({
        format: 'discord',
        event: 'needs_input',
        pane: 'Claude',
      }),
      'local'
    )
    expect(store.history).toHaveLength(1)

    // Repeat transition within cooldown should be deduplicated
    await store.notifyPaneTransition({
      paneId: 'p1',
      paneTitle: 'Claude',
      deskName: 'local',
      prevStatus: 'running',
      nextStatus: 'needs_input',
    })
    expect(sendCommandMock).toHaveBeenCalledTimes(1)
  })
})
