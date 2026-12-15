import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { buildAgentCliArgs, useAssembleStore } from './assembleStore'
import { useGridStore } from './gridStore'

const sendCommandMock = vi.fn().mockResolvedValue({})

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: sendCommandMock,
  }),
}))

describe('buildAgentCliArgs', () => {
  it('formats model and extra CLI flags cleanly', () => {
    expect(buildAgentCliArgs('', '')).toBeUndefined()
    expect(buildAgentCliArgs('claude-3-7-sonnet', '--dangerously-skip-permissions')).toEqual([
      '--model',
      'claude-3-7-sonnet',
      '--dangerously-skip-permissions',
    ])
  })
})

describe('useAssembleStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    sendCommandMock.mockClear()
  })

  it('launches a run, spawns first stage pane, and advances to next stage on completion', async () => {
    const store = useAssembleStore()
    const gridStore = useGridStore()

    const initialRun = {
      id: 'asm_123',
      goal: 'Add tests',
      cwd: '/tmp/app',
      status: 'running',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'planning',
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Plan tests',
          handoff_id: '',
          output: '',
        },
        {
          config: {
            role: 'developing',
            enabled: true,
            agent: 'codex',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Write tests',
          handoff_id: '',
          output: '',
        },
      ],
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({
        json: async () => ({ ok: true, run: initialRun }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [{ ...initialRun.stages[0], status: 'running' }, initialRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [{ ...initialRun.stages[0], status: 'completed' }, initialRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [
              { ...initialRun.stages[0], status: 'completed' },
              { ...initialRun.stages[1], status: 'running' },
            ],
          },
        }),
      })

    vi.stubGlobal('fetch', fetchMock)

    await store.launchRun({
      goal: 'Add tests',
      cwd: '/tmp/app',
      stages: initialRun.stages.map((s) => s.config as any),
    })

    expect(store.activeRun?.id).toBe('asm_123')
    expect(store.activeStageRole).toBe('planning')
    expect(gridStore.activePanes).toHaveLength(1)
    expect(gridStore.activePanes[0].shell).toBe('claude')

    await store.completeActiveStageAndAdvance()
    expect(store.activeStageRole).toBe('developing')
    expect(gridStore.activePanes).toHaveLength(2)
    expect(gridStore.activePanes[1].shell).toBe('codex')

    vi.unstubAllGlobals()
  })
})
