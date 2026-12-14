import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useGridStore } from './gridStore'
import { useProfileStore } from './profileStore'

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: vi.fn().mockResolvedValue({}),
  }),
}))

describe('useProfileStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('saves current layout, applies it to a new workspace, and deletes custom profiles', async () => {
    const gridStore = useGridStore()
    const profileStore = useProfileStore()

    gridStore.addAgentPane('NioAI', '/tmp/app')
    gridStore.addShellPane('Shell', '/tmp/app')

    const saved = profileStore.saveCurrentLayout('API + Agent', 'Backend debugging setup')
    expect(saved).not.toBeNull()
    expect(saved?.panes).toHaveLength(2)
    expect(profileStore.customProfiles).toHaveLength(1)

    const applied = await profileStore.applyProfile(saved!.id, 'new_workspace')
    expect(applied.ok).toBe(true)
    expect(gridStore.activePanes).toHaveLength(2)

    profileStore.deleteProfile(saved!.id)
    expect(profileStore.customProfiles).toHaveLength(0)
  })
})
