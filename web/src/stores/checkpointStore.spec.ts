import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useCheckpointStore } from './checkpointStore'

describe('useCheckpointStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('creates, restores, and deletes checkpoints', async () => {
    const store = useCheckpointStore()
    const cp = {
      id: 'cp_1',
      cwd: '/tmp/app',
      label: 'Before refactor',
      ref_name: 'refs/niocm/checkpoints/cp_1',
      commit: 'abcdef123456',
      head: '123456abcdef',
      created_at_ms: 1000,
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ json: async () => ({ ok: true, checkpoint: cp }) })
      .mockResolvedValueOnce({ json: async () => ({ ok: true, checkpoint: cp }) })
      .mockResolvedValueOnce({ json: async () => ({ ok: true }) })

    vi.stubGlobal('fetch', fetchMock)

    const created = await store.createCheckpoint('/tmp/app', 'Before refactor')
    expect(created?.id).toBe('cp_1')
    expect(store.checkpoints).toHaveLength(1)

    const restored = await store.restoreCheckpoint('cp_1', '/tmp/app')
    expect(restored).toBe(true)

    await store.deleteCheckpoint('cp_1')
    expect(store.checkpoints).toHaveLength(0)

    vi.unstubAllGlobals()
  })
})
