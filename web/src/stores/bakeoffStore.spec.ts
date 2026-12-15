import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useBakeoffStore } from './bakeoffStore'
import { useGridStore } from './gridStore'

const sendCommandMock = vi.fn().mockResolvedValue({})

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: sendCommandMock,
  }),
}))

describe('useBakeoffStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    sendCommandMock.mockClear()
  })

  it('spawns two contender panes, compares diffs, and picks a winner', async () => {
    const store = useBakeoffStore()
    const gridStore = useGridStore()

    const initialRun = {
      id: 'bk_1',
      prompt: 'Add feature',
      cwd: '/tmp/app',
      status: 'running',
      winner_id: '',
      created_at_ms: 1,
      contenders: [
        {
          config: { id: 'A', agent: 'claude', desk_id: 'local', model: '', extra_flags: '', use_gpu_hub: false },
          branch: 'bakeoff-1-a',
          worktree_path: '/tmp/app-wt-a',
          status: 'running',
          prompt: 'Prompt A',
          files_changed: 0,
          additions: 0,
          deletions: 0,
          changed_files: [],
          diff_preview: '',
        },
        {
          config: { id: 'B', agent: 'codex', desk_id: 'local', model: '', extra_flags: '', use_gpu_hub: false },
          branch: 'bakeoff-1-b',
          worktree_path: '/tmp/app-wt-b',
          status: 'running',
          prompt: 'Prompt B',
          files_changed: 0,
          additions: 0,
          deletions: 0,
          changed_files: [],
          diff_preview: '',
        },
      ],
    }

    const comparedRun = {
      ...initialRun,
      contenders: [
        { ...initialRun.contenders[0], files_changed: 2, additions: 10, deletions: 1 },
        { ...initialRun.contenders[1], files_changed: 1, additions: 4, deletions: 0 },
      ],
    }

    const pickedRun = {
      ...comparedRun,
      status: 'completed',
      winner_id: 'A',
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ json: async () => ({ ok: true, run: initialRun }) })
      .mockResolvedValueOnce({ json: async () => ({ ok: true, run: comparedRun }) })
      .mockResolvedValueOnce({ json: async () => ({ ok: true, run: pickedRun }) })

    vi.stubGlobal('fetch', fetchMock)

    await store.launchBakeoff({
      prompt: 'Add feature',
      cwd: '/tmp/app',
      contenders: initialRun.contenders.map((c) => c.config),
    })

    expect(gridStore.activePanes).toHaveLength(2)
    expect(gridStore.activePanes[0].shell).toBe('claude')
    expect(gridStore.activePanes[0].cwd).toBe('/tmp/app-wt-a')
    expect(gridStore.activePanes[1].shell).toBe('codex')
    expect(gridStore.activePanes[1].cwd).toBe('/tmp/app-wt-b')

    await store.compareRun('bk_1')
    expect(store.activeRun?.contenders[0].files_changed).toBe(2)

    await store.pickWinner('bk_1', 'A')
    expect(store.activeRun?.status).toBe('completed')
    expect(store.activeRun?.winner_id).toBe('A')

    vi.unstubAllGlobals()
  })
})
